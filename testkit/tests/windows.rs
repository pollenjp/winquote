//! The crate against the real readers: `CreateProcessW`, cmd.exe, Windows
//! PowerShell 5.1 and PowerShell 7. Windows only.
#![cfg(windows)]

use std::path::{Path, PathBuf};

use testkit::cases::hard_args;
use testkit::oracle::{self, Module};
use testkit::random::Rng;
use testkit::win::{self, CMD_FORMS, Programs};

const ECHO: &str = env!("CARGO_BIN_EXE_argv-echo");

type Case = (String, Vec<String>);

fn programs() -> &'static Programs {
    win::programs(Path::new(ECHO))
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(ECHO)
        .parent()
        .expect("echo directory")
        .join("winquote-rt")
        .join(name);
    std::fs::create_dir_all(&dir).expect("create scratch directory");
    dir
}

fn accepted(module: Module, arg: &str) -> bool {
    oracle::expected(module, "x.exe", &[arg.to_owned()]).is_none()
}

/// The cases a module accepts, with the given programs: every hard argument
/// alone, all of them at once, no arguments, 200 arguments, one long
/// argument, and random cases.
fn cases(module: Module, programs: &[String]) -> Vec<Case> {
    let hard: Vec<String> = hard_args()
        .into_iter()
        .filter(|a| accepted(module, a))
        .collect();
    let mut out: Vec<Case> = hard
        .iter()
        .map(|a| (programs[0].clone(), vec![a.clone()]))
        .collect();
    for program in programs {
        out.push((program.clone(), hard.clone()));
        out.push((program.clone(), Vec::new()));
    }

    let many: Vec<String> = (0..200)
        .map(|i| match module {
            Module::PowerShell => format!("a{i} b&c"),
            _ => format!("a{i} \"b\\\" c&d"),
        })
        .collect();
    out.push((programs[0].clone(), many));
    let pattern: String = "ab c\\\"d&e^f(g)'h\u{2019}i\u{1f600}j\\ "
        .chars()
        .filter(|c| accepted(module, &c.to_string()))
        .collect();
    let length = if module == Module::Cmd { 2_000 } else { 5_000 };
    let long: String = pattern.chars().cycle().take(length).chain(['x']).collect();
    out.push((programs[0].clone(), vec![long, "after".to_owned()]));
    if module == Module::Cmd {
        // A line of 8,100 bytes: close to cmd.exe's limit, with room for the
        // text the `&&` and block forms put around it.
        let base = winquote::cmd::join(&programs[0], ["x"])
            .expect("accepted")
            .len()
            - 1;
        out.push((programs[0].clone(), vec!["a".repeat(8_100 - base)]));
    }

    for seed in testkit::seeds() {
        let mut rng = Rng::new(seed ^ 0x77 ^ module as u64);
        let mut added = 0;
        while added < 300 {
            let args = rng.args(module);
            if oracle::expected(module, "x.exe", &args).is_none() {
                out.push((programs[rng.below(programs.len())].clone(), args));
                added += 1;
            }
        }
    }
    out
}

fn assert_no_failures(what: &str, failures: Vec<String>) {
    let shown: Vec<&String> = failures.iter().take(20).collect();
    assert!(
        failures.is_empty(),
        "{what}: {} failures, first ones:\n{shown:#?}",
        failures.len()
    );
}

fn failures<T: std::fmt::Debug>(items: &[T], results: Vec<Result<(), String>>) -> Vec<String> {
    items
        .iter()
        .zip(results)
        .filter_map(|(item, result)| result.err().map(|why| format!("{item:?}: {why}")))
        .collect()
}

#[test]
fn msvcrt_through_create_process() {
    let p = programs();
    let mut list = p.common();
    list.push(p.expanding.clone());
    let cases = cases(Module::Msvcrt, &list);
    let results = win::parallel(&cases, |(program, args)| {
        let line = winquote::msvcrt::join(program, args).map_err(|e| e.to_string())?;
        win::run_msvcrt(program, &line)?.check(Some(program), args)
    });
    assert_no_failures("msvcrt", failures(&cases, results));
}

#[test]
fn cmd_in_every_form() {
    let cases = cases(Module::Cmd, &programs().common());
    let jobs: Vec<(win::CmdForm, &Case)> = cases
        .iter()
        .flat_map(|case| CMD_FORMS.iter().map(move |form| (*form, case)))
        .collect();
    let results = win::parallel(&jobs, |(form, (program, args))| {
        let line = winquote::cmd::join(program, args).map_err(|e| e.to_string())?;
        win::run_cmd(*form, &line)?.check(Some(program), args)
    });
    assert_no_failures("cmd", failures(&jobs, results));
}

#[test]
fn cmd_from_a_batch_file() {
    let cases = cases(Module::Cmd, &programs().common());
    let lines: Vec<String> = cases
        .iter()
        .map(|(program, args)| winquote::cmd::join(program, args).expect("accepted case"))
        .collect();
    let seen = win::run_batch(&scratch("batch"), "cases", &lines).expect("batch file runs");
    let results = seen
        .iter()
        .zip(&cases)
        .map(|(seen, (program, args))| match seen {
            Some(seen) => seen.check(Some(program), args),
            None => Err("did not run".to_owned()),
        })
        .collect();
    assert_no_failures("cmd batch", failures(&cases, results));
}

const POWERSHELL_RUNS: [(&str, &str); 5] = [
    ("powershell.exe", ""),
    ("pwsh.exe", ""),
    ("pwsh.exe", "$PSNativeCommandArgumentPassing = 'Legacy'"),
    ("pwsh.exe", "$PSNativeCommandArgumentPassing = 'Standard'"),
    ("pwsh.exe", "$PSNativeCommandArgumentPassing = 'Windows'"),
];

#[test]
fn powershell_from_scripts() {
    let p = programs();
    let mut list = p.common();
    list.push(p.expanding.clone());
    let cases = cases(Module::PowerShell, &list);
    let lines: Vec<String> = cases
        .iter()
        .map(|(program, args)| winquote::powershell::join(program, args).expect("accepted case"))
        .collect();
    let dir = scratch("powershell");
    let mut all = Vec::new();
    for (run, (shell, preamble)) in POWERSHELL_RUNS.iter().enumerate() {
        let seen = win::run_ps_script(shell, &dir, &format!("cases{run}"), preamble, &lines)
            .unwrap_or_else(|why| panic!("{shell} {preamble}: {why}"));
        let results = seen
            .iter()
            .zip(&cases)
            .map(|(seen, (program, args))| match seen {
                Some(seen) => seen.check(Some(program), args),
                None => Err("did not run".to_owned()),
            })
            .collect();
        for failure in failures(&cases, results) {
            all.push(format!("{shell} [{preamble}] {failure}"));
        }
    }
    assert_no_failures("powershell scripts", all);
}

#[test]
fn powershell_with_command() {
    let p = programs();
    let mut list = p.common();
    list.push(p.expanding.clone());
    let hard: Vec<String> = hard_args()
        .into_iter()
        .filter(|a| accepted(Module::PowerShell, a))
        .collect();
    let mut cases: Vec<Case> = list
        .iter()
        .map(|program| (program.clone(), hard.clone()))
        .collect();
    let mut rng = Rng::new(0x5eed_0002);
    while cases.len() < list.len() + 10 {
        let args = rng.args(Module::PowerShell);
        if oracle::expected(Module::PowerShell, "x.exe", &args).is_none() {
            cases.push((list[rng.below(list.len())].clone(), args));
        }
    }
    let jobs: Vec<(&str, &Case)> = ["powershell.exe", "pwsh.exe"]
        .iter()
        .flat_map(|shell| cases.iter().map(move |case| (*shell, case)))
        .collect();
    let results = win::parallel(&jobs, |(shell, (program, args))| {
        let code = winquote::powershell::join(program, args).map_err(|e| e.to_string())?;
        win::run_ps_command(shell, &code)?.check(Some(program), args)
    });
    assert_no_failures("powershell -Command", failures(&jobs, results));
}

const SHELLS: [&str; 2] = ["powershell.exe", "pwsh.exe"];

/// Copies `argv-echo` to `dir\rel` and returns the path.
fn put(dir: &Path, rel: &str) -> String {
    let target = dir.join(rel);
    std::fs::create_dir_all(target.parent().expect("parent")).expect("create directory");
    std::fs::copy(ECHO, &target).expect("copy argv-echo");
    target.to_str().expect("UTF-8 path").to_owned()
}

/// PowerShell reads the program after `&` as a wildcard pattern: Windows
/// PowerShell 5.1 always (and then starts whatever file matches), PowerShell 7
/// when no file has the literal path. The crate's code must start exactly the
/// named file, and nothing when that file is missing.
#[test]
fn powershell_starts_only_the_named_program() {
    let dir = scratch("decoys");
    let real = put(&dir, r"q[1]\argv-echo.exe");
    // `q[1]` read as a pattern matches `q1`.
    put(&dir, r"q1\argv-echo.exe");
    // The escaped spelling of `q[1]`, as a literal path.
    put(&dir, r"q`[1`]\argv-echo.exe");
    // Missing; `[ab]c` read as a pattern matches `ac`.
    let missing = dir.join(r"[ab]c\argv-echo.exe");
    let missing = missing.to_str().expect("UTF-8 path");
    put(&dir, r"ac\argv-echo.exe");

    let args = strings(["a[b]", "[x", "y]", "*", "q?", "`"]);
    let mut all = Vec::new();
    for shell in SHELLS {
        let code = winquote::powershell::join(&real, &args).expect("accepted");
        if let Err(why) =
            win::run_ps_command(shell, &code).and_then(|s| s.check(Some(&real), &args))
        {
            all.push(format!("{shell}: {why}"));
        }
        let code = winquote::powershell::join(missing, &args).expect("accepted");
        let output = win::ps_command_output(shell, &code, &[]).expect("runs");
        let stdout = String::from_utf8_lossy(&output.stdout);
        if output.status.success() || !stdout.is_empty() {
            all.push(format!(
                "{shell}: a missing program ran something: status {:?}, stdout {stdout:?}",
                output.status.code()
            ));
        }
    }
    assert_no_failures("powershell decoys", all);
}

/// The suffix the docs recommend for `-Command`.
const EXIT_SUFFIX: &str = "; if ($?) { exit 0 }; if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1";

/// With the recommended suffix, PowerShell exits with the program's exit code,
/// and with 1 when the program did not start.
#[test]
fn powershell_exit_code_with_the_recommended_suffix() {
    let p = programs();
    let missing = format!("{}-missing.exe", p.plain.trim_end_matches(".exe"));
    let mut all = Vec::new();
    for shell in SHELLS {
        for (program, exit, want) in [
            (&p.plain, "0", 0),
            (&p.plain, "3", 3),
            (&p.wildcard, "4", 4),
            (&missing, "0", 1),
        ] {
            let code = winquote::powershell::join(program, ["x"]).expect("accepted");
            let code = format!("{code}{EXIT_SUFFIX}");
            let output =
                win::ps_command_output(shell, &code, &[("ARGV_ECHO_EXIT", exit)]).expect("runs");
            if output.status.code() != Some(want) {
                all.push(format!(
                    "{shell} {program} exiting with {exit}: status {:?}, want {want}",
                    output.status.code()
                ));
            }
        }
    }
    assert_no_failures("powershell exit codes", all);
}

fn strings<const N: usize>(items: [&str; N]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// The harness must see breakage: strings known to be read wrongly must fail
/// the checks, so that the round trips above mean something.
#[test]
fn harness_detects_known_breakage() {
    let p = programs();

    // The original bug: without `@`, `cmd.exe /d /c <S>` strips the quote that
    // protects `&` in the path. The crate's own line passes in the same form.
    let args = strings(["x y", "a&b"]);
    let bare = format!("\"{}\" ^\"x y^\" a^&b", p.special);
    let result = win::run_cmd(win::CmdForm::SlashCBare, &bare);
    assert!(
        result
            .and_then(|seen| seen.check(Some(&p.special), &args))
            .is_err()
    );
    let good = winquote::cmd::join(&p.special, &args).expect("accepted");
    let result = win::run_cmd(win::CmdForm::SlashCBare, &good);
    assert_eq!(
        result.and_then(|seen| seen.check(Some(&p.special), &args)),
        Ok(())
    );

    // A trailing backslash before the closing quote must be doubled.
    let bad = format!("\"{}\" \"a b\\\" c", p.plain);
    let seen = win::run_msvcrt(&p.plain, &bad).expect("runs");
    assert!(
        seen.check(Some(&p.plain), &strings(["a b\\", "c"]))
            .is_err()
    );

    // Windows PowerShell 5.1 mangles what `powershell::quote` refuses.
    for arg in ["a b\\", "a\"b", ""] {
        let code = format!("& '{}' '{arg}' 'z'", p.plain);
        let seen = win::run_ps_command("powershell.exe", &code).expect("runs");
        assert!(seen.check(None, &strings([arg, "z"])).is_err(), "{arg:?}");
    }

    // Both versions swallow `--%` and unquote what follows.
    for shell in ["powershell.exe", "pwsh.exe"] {
        let code = format!("& '{}' '--%' 'a b'", p.plain);
        let seen = win::run_ps_command(shell, &code).expect("runs");
        assert!(
            seen.check(None, &strings(["--%", "a b"])).is_err(),
            "{shell}"
        );
    }

    // Windows PowerShell 5.1 reads the program of `&` as a wildcard pattern:
    // the plain literal of 0.1.0 fails on a pattern it cannot parse, and starts
    // another file that matches. PowerShell 7 reads the literal path.
    let plain_literal = |program: &str| format!("& '{}' 'z'", program.replace('\'', "''"));
    let wildcard_ascii = put(&scratch("old-form"), r"a[]b x[y\argv-echo.exe");
    let outcome = win::run_ps_command("powershell.exe", &plain_literal(&wildcard_ascii));
    assert!(outcome.is_err(), "{outcome:?}");
    let dir = scratch("old-form-decoy");
    let real = put(&dir, r"q[1]\argv-echo.exe");
    put(&dir, r"q1\argv-echo.exe");
    let seen = win::run_ps_command("powershell.exe", &plain_literal(&real)).expect("runs");
    assert!(
        seen.check(Some(&real), &strings(["z"])).is_err(),
        "{seen:?}"
    );
    let seen = win::run_ps_command("pwsh.exe", &plain_literal(&real)).expect("runs");
    assert_eq!(seen.check(Some(&real), &strings(["z"])), Ok(()));

    // `; exit $LASTEXITCODE`, recommended by 0.1.0, exits with 0 when the
    // program did not start.
    for shell in SHELLS {
        let code = format!(
            "& '{}-missing.exe' 'z'; exit $LASTEXITCODE",
            p.plain.trim_end_matches(".exe")
        );
        let output = win::ps_command_output(shell, &code, &[]).expect("runs");
        assert_eq!(output.status.code(), Some(0), "{shell}");
    }

    // Windows PowerShell 5.1 reads a script without a byte order mark in the
    // ANSI code page. A non-ASCII literal is then misread (U+00D1 is C3 91 in
    // UTF-8, and 0x91 is a single quote in code page 1252); the crate's
    // printable-ASCII form is read as written.
    if win::ansi_code_page() != 65001 {
        let dir = scratch("canary");
        let args = strings(["\u{d1}x y", "z"]);
        let literal = format!("& '{}' '\u{d1}x y' 'z'", p.plain);
        let outcome = win::run_ps_script("powershell.exe", &dir, "ansi-literal", "", &[literal]);
        let read_as_written = matches!(
            &outcome,
            Ok(seen) if seen[0].as_ref().is_some_and(|s| s.check(None, &args).is_ok())
        );
        assert!(
            !read_as_written,
            "the ANSI misreading did not show: {outcome:?}"
        );

        let code = winquote::powershell::join(&p.plain, &args).expect("accepted");
        let seen =
            win::run_ps_script("powershell.exe", &dir, "ansi-crate", "", &[code]).expect("runs");
        assert_eq!(seen[0].as_ref().map(|s| s.check(None, &args)), Some(Ok(())));
    }
}

/// The batch-file and cmd.exe checks against Windows' own path normalization:
/// every program that `GetFullPathNameW` turns into a batch file or cmd.exe
/// must be refused (refusing more is allowed).
#[test]
fn program_checks_cover_windows_path_normalization() {
    let mut programs = testkit::cases::hard_programs();
    programs.extend(testkit::cases::tricky_programs());
    let mut failures = Vec::new();
    let mut batch_like = 0;
    for program in programs.iter().filter(|p| !p.contains('\0')) {
        let Some(full) = win::full_path(program) else {
            continue;
        };
        let name = full.rsplit(['\\', '/']).next().unwrap_or("");
        let name = name.split(':').next().unwrap_or("").to_ascii_lowercase();
        let batch = name.ends_with(".bat") || name.ends_with(".cmd");
        let cmd = name == "cmd.exe" || name == "cmd";
        if !(batch || cmd) {
            continue;
        }
        batch_like += 1;
        for module in oracle::MODULES {
            if module.join(program, &["x".to_owned()]).is_ok() {
                failures.push(format!(
                    "{module:?} accepts {program:?}, which Windows reads as {full:?}"
                ));
            }
        }
    }
    assert!(
        batch_like > 100,
        "only {batch_like} programs normalize to a batch file or cmd.exe"
    );
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
