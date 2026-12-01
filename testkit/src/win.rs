//! Runs strings through the real readers on Windows and reads back what
//! `argv-echo` received.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

/// What one run of `argv-echo` reported.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    /// The `ARGV_ECHO_TAG` it ran with, if any.
    pub tag: Option<String>,
    /// Its command line, as `GetCommandLineW` returned it.
    pub cmdline: String,
    /// argv from Rust's `std::env::args_os`.
    pub std: Vec<String>,
    /// argv from `CommandLineToArgvW`.
    pub shell32: Vec<String>,
    /// argv from the Universal C runtime.
    pub ucrt: Vec<String>,
}

impl Seen {
    /// Checks that all three parsers saw `args` after argv\[0\], and argv\[0\]
    /// equal to `program` when given.
    pub fn check(&self, program: Option<&str>, args: &[String]) -> Result<(), String> {
        for (name, argv) in [
            ("std", &self.std),
            ("shell32", &self.shell32),
            ("ucrt", &self.ucrt),
        ] {
            let (first, rest) = argv
                .split_first()
                .ok_or_else(|| format!("{name}: empty argv"))?;
            if rest != args {
                return Err(format!(
                    "{name} saw {rest:?} (command line {:?})",
                    self.cmdline
                ));
            }
            if let Some(program) = program {
                if first != program {
                    return Err(format!("{name} saw argv[0] {first:?}"));
                }
            }
        }
        Ok(())
    }
}

fn decode_hex(field: &str) -> String {
    if field == "-" {
        return String::new();
    }
    let units: Vec<u16> = (0..field.len())
        .step_by(4)
        .map(|i| u16::from_str_radix(&field[i..i + 4], 16).expect("hex field"))
        .collect();
    String::from_utf16(&units).expect("valid UTF-16")
}

/// Parses the output of one or more runs of `argv-echo`.
pub fn parse_output(text: &str) -> Vec<Seen> {
    let mut all = Vec::new();
    let mut current: Option<Seen> = None;
    for line in text.lines() {
        let mut fields = line.split(' ');
        let name = fields.next().unwrap_or("");
        let values: Vec<String> = fields.map(decode_hex).collect();
        match name {
            "tag" => {
                all.extend(current.take());
                current = Some(Seen {
                    tag: values.into_iter().next(),
                    ..Seen::default()
                });
            }
            "cmdline" => {
                // Without tags, a new report starts at each command line.
                if current
                    .as_ref()
                    .is_some_and(|seen| !seen.cmdline.is_empty() || !seen.std.is_empty())
                {
                    all.extend(current.take());
                }
                current.get_or_insert_with(Seen::default).cmdline = values.join(" ");
            }
            "std" => current.get_or_insert_with(Seen::default).std = values,
            "shell32" => current.get_or_insert_with(Seen::default).shell32 = values,
            "ucrt" => current.get_or_insert_with(Seen::default).ucrt = values,
            _ => {}
        }
    }
    if let Some(seen) = current {
        all.push(seen);
    }
    all
}

/// Copies of `argv-echo` in directories whose names matter to the readers.
#[derive(Debug, Clone)]
pub struct Programs {
    /// `…\plain\argv-echo.exe`.
    pub plain: String,
    /// `…\a b\argv-echo.exe`.
    pub spaced: String,
    /// A directory name full of characters special to cmd.exe and PowerShell
    /// (but no `%` or `!`).
    pub special: String,
    /// `…\%USERNAME% !OS! x\argv-echo.exe`, which cmd.exe cannot be given.
    pub expanding: String,
}

impl Programs {
    /// The programs every module accepts.
    pub fn common(&self) -> Vec<String> {
        vec![
            self.plain.clone(),
            self.spaced.clone(),
            self.special.clone(),
        ]
    }
}

/// Makes the copies once per test process.
pub fn programs(echo: &Path) -> &'static Programs {
    static PROGRAMS: OnceLock<Programs> = OnceLock::new();
    PROGRAMS.get_or_init(|| {
        let base = echo.parent().expect("echo directory").join("winquote-rt");
        let copy = |dir: &str| -> String {
            let dir: PathBuf = base.join(dir);
            std::fs::create_dir_all(&dir).expect("create directory");
            let target = dir.join("argv-echo.exe");
            std::fs::copy(echo, &target).expect("copy argv-echo");
            target.to_str().expect("UTF-8 path").to_owned()
        };
        Programs {
            plain: copy("plain"),
            spaced: copy("a b"),
            special: copy(
                "x&y (z)^q$w@e'r`t~u;i,o=p+a#s{d}f[g]h \u{2019}\u{2018}\u{201a}\u{201b} 日本",
            ),
            expanding: copy("%USERNAME% !OS! x"),
        }
    })
}

fn single(output: &Output, what: &str) -> Result<Seen, String> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut all = parse_output(&stdout);
    if all.len() != 1 || !output.status.success() {
        return Err(format!(
            "{what}: {} reports, status {:?}, stderr {:?}",
            all.len(),
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(all.remove(0))
}

/// Starts the program with exactly `line` as its command line (no shell).
/// `line` must be the output of `msvcrt::join(program, …)`.
pub fn run_msvcrt(program: &str, line: &str) -> Result<Seen, String> {
    let quoted = format!("\"{program}\"");
    let rest = line
        .strip_prefix(&quoted)
        .ok_or("the line does not start with the quoted program")?;
    let mut command = Command::new(program);
    match rest.strip_prefix(' ') {
        Some(raw) => {
            command.raw_arg(raw);
        }
        None if rest.is_empty() => {}
        None => return Err("no space after the program".to_owned()),
    }
    let output = command.output().map_err(|e| format!("spawn: {e}"))?;
    let seen = single(&output, line)?;
    if seen.cmdline != line {
        return Err(format!("the program got {:?} instead", seen.cmdline));
    }
    Ok(seen)
}

/// How cmd.exe is handed the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmdForm {
    /// `cmd.exe /d /s /c "<S>"`
    SlashSQuoted,
    /// `cmd.exe /d /c "<S>"`
    SlashCQuoted,
    /// `cmd.exe /d /c <S>`
    SlashCBare,
    /// `cmd.exe /d /s /c <S>`
    SlashSBare,
    /// `cmd.exe /d /v:on /s /c "<S>"`
    DelayedExpansion,
    /// `cmd.exe /d /e:off /s /c "<S>"`
    NoExtensions,
}

/// All forms.
pub const CMD_FORMS: [CmdForm; 6] = [
    CmdForm::SlashSQuoted,
    CmdForm::SlashCQuoted,
    CmdForm::SlashCBare,
    CmdForm::SlashSBare,
    CmdForm::DelayedExpansion,
    CmdForm::NoExtensions,
];

/// Runs `line` with cmd.exe in `form`.
pub fn run_cmd(form: CmdForm, line: &str) -> Result<Seen, String> {
    let raw = match form {
        CmdForm::SlashSQuoted => format!("/d /s /c \"{line}\""),
        CmdForm::SlashCQuoted => format!("/d /c \"{line}\""),
        CmdForm::SlashCBare => format!("/d /c {line}"),
        CmdForm::SlashSBare => format!("/d /s /c {line}"),
        CmdForm::DelayedExpansion => format!("/d /v:on /s /c \"{line}\""),
        CmdForm::NoExtensions => format!("/d /e:off /s /c \"{line}\""),
    };
    let output = Command::new("cmd.exe")
        .raw_arg(&raw)
        .output()
        .map_err(|e| format!("spawn cmd.exe: {e}"))?;
    single(&output, &format!("cmd.exe {raw}"))
}

fn by_tag(output: &Output, count: usize, what: &str) -> Result<Vec<Option<Seen>>, String> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut slots = vec![None; count];
    for seen in parse_output(&stdout) {
        let index: usize = seen
            .tag
            .as_deref()
            .and_then(|t| t.parse().ok())
            .ok_or_else(|| format!("{what}: report without a tag"))?;
        *slots.get_mut(index).ok_or("tag out of range")? = Some(seen);
    }
    if !output.status.success() || !output.stderr.is_empty() {
        return Err(format!(
            "{what}: status {:?}, stderr {:?}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(slots)
}

/// Runs each line from one batch file (UTF-8, `chcp 65001`), tagging each
/// run with its index.
pub fn run_batch(dir: &Path, name: &str, lines: &[String]) -> Result<Vec<Option<Seen>>, String> {
    let mut text = String::from("@echo off\r\nchcp 65001 >nul\r\n");
    for (index, line) in lines.iter().enumerate() {
        text.push_str(&format!("set \"ARGV_ECHO_TAG={index}\"\r\n{line}\r\n"));
    }
    let path = dir.join(format!("{name}.bat"));
    std::fs::write(&path, text).map_err(|e| format!("write batch file: {e}"))?;
    let output = Command::new("cmd.exe")
        .raw_arg(format!("/d /c \"{}\"", path.display()))
        .output()
        .map_err(|e| format!("spawn cmd.exe: {e}"))?;
    by_tag(&output, lines.len(), "batch file")
}

/// Runs each line from one PowerShell script (`-File`) after `preamble`,
/// tagging each run with its index.
///
/// The script is written as UTF-8 without a byte order mark, which Windows
/// PowerShell 5.1 reads in the ANSI code page: the lines must be ASCII to be
/// read as written.
pub fn run_ps_script(
    shell: &str,
    dir: &Path,
    name: &str,
    preamble: &str,
    lines: &[String],
) -> Result<Vec<Option<Seen>>, String> {
    let mut text = format!("{preamble}\r\n");
    for (index, line) in lines.iter().enumerate() {
        text.push_str(&format!("$env:ARGV_ECHO_TAG = '{index}'\r\n{line}\r\n"));
    }
    let path = dir.join(format!("{name}.ps1"));
    std::fs::write(&path, text).map_err(|e| format!("write script: {e}"))?;
    let output = Command::new(shell)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&path)
        .output()
        .map_err(|e| format!("spawn {shell}: {e}"))?;
    by_tag(&output, lines.len(), &format!("{shell} -File {name}"))
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetACP() -> u32;
}

/// The ANSI code page of this system (1252 on GitHub's runners).
pub fn ansi_code_page() -> u32 {
    // SAFETY: GetACP takes no arguments and only returns a number.
    unsafe { GetACP() }
}

/// Runs `code` with `shell -Command <code>`.
pub fn run_ps_command(shell: &str, code: &str) -> Result<Seen, String> {
    let output = Command::new(shell)
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
        .arg(code)
        .output()
        .map_err(|e| format!("spawn {shell}: {e}"))?;
    single(&output, &format!("{shell} -Command {code}"))
}

/// Runs `job` over `items` on a few threads, keeping the order.
pub fn parallel<T: Sync, R: Send>(items: &[T], job: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8);
    let chunk = items.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let handles: Vec<_> = items
            .chunks(chunk)
            .map(|part| scope.spawn(|| part.iter().map(&job).collect::<Vec<R>>()))
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("worker"))
            .collect()
    })
}
