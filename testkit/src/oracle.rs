//! The refusal rules, restated independently of the crate's code.

use winquote::ErrorKind;

/// A module of the crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Module {
    /// `winquote::msvcrt`.
    Msvcrt,
    /// `winquote::cmd`.
    Cmd,
    /// `winquote::powershell`.
    PowerShell,
}

/// All modules.
pub const MODULES: [Module; 3] = [Module::Msvcrt, Module::Cmd, Module::PowerShell];

impl Module {
    /// Calls the module's `join`.
    pub fn join(self, program: &str, args: &[String]) -> Result<String, winquote::Error> {
        match self {
            Module::Msvcrt => winquote::msvcrt::join(program, args),
            Module::Cmd => winquote::cmd::join(program, args),
            Module::PowerShell => winquote::powershell::join(program, args),
        }
    }
}

/// A character cmd.exe cannot be given.
fn cmd_char(c: char) -> Option<ErrorKind> {
    if c == '\0' {
        Some(ErrorKind::Nul)
    } else if c == '%' {
        Some(ErrorKind::Percent)
    } else if c == '!' {
        Some(ErrorKind::Exclamation)
    } else if (c as u32) < 0x20 && c != '\t' {
        Some(ErrorKind::ControlCharacter)
    } else {
        None
    }
}

/// The last path components `program` may resolve to: as written, and after
/// applying `.`/`..` segments in the two plausible readings of segments made
/// only of dots and spaces (only `..` goes up, or anything starting with `..`
/// goes up). Lower-cased, drive designator removed.
fn last_components(program: &str) -> Vec<String> {
    let mut lower = program.to_ascii_lowercase();
    let drive = lower.len() >= 2
        && lower.as_bytes()[1] == b':'
        && lower.as_bytes()[0].is_ascii_alphabetic();
    if drive {
        lower.drain(..2);
    }
    let segments: Vec<&str> = lower.split(['\\', '/']).collect();
    let mut out = vec![segments.last().copied().unwrap_or("").to_owned()];
    for loose in [false, true] {
        let mut kept: Vec<&str> = Vec::new();
        for segment in &segments {
            let dots_and_spaces = segment.chars().all(|c| c == '.' || c == ' ');
            let up = *segment == ".." || (loose && dots_and_spaces && segment.starts_with(".."));
            if up {
                kept.pop();
            } else if !dots_and_spaces {
                kept.push(segment);
            }
        }
        if let Some(last) = kept.last() {
            out.push((*last).to_owned());
        }
    }
    out
}

/// Whether a program names a batch file: in a possible last path component,
/// `.bat` or `.cmd` followed only by dots and spaces up to the end or a `:`.
pub fn names_batch_file(program: &str) -> bool {
    last_components(program).iter().any(|component| {
        [".bat", ".cmd"].iter().any(|extension| {
            let mut from = 0;
            while let Some(found) = component[from..].find(extension) {
                let after = &component[from + found + extension.len()..];
                let rest = after.trim_start_matches(['.', ' ']);
                if rest.is_empty() || rest.starts_with(':') {
                    return true;
                }
                from += found + 1;
            }
            false
        })
    })
}

/// Whether a program names cmd.exe: a possible last path component that is
/// `cmd` or `cmd.exe`, ignoring trailing dots and spaces and a stream after `:`.
pub fn names_cmd_exe(program: &str) -> bool {
    last_components(program).iter().any(|component| {
        let name = component.split(':').next().unwrap_or("");
        let name = name.trim_end_matches(['.', ' ']);
        name == "cmd" || name == "cmd.exe"
    })
}

/// The error `join` must return, or `None` if it must succeed. Reports the
/// first problem: the program first (empty, then its first refused character,
/// then cmd.exe, then a batch file), then each argument in order.
pub fn expected(module: Module, program: &str, args: &[String]) -> Option<ErrorKind> {
    if program.is_empty() {
        return Some(ErrorKind::EmptyProgram);
    }
    for c in program.chars() {
        let kind = match (c, module) {
            ('\0', _) => Some(ErrorKind::Nul),
            ('"', _) => Some(ErrorKind::QuoteInProgram),
            (_, Module::Cmd) => cmd_char(c),
            _ => None,
        };
        if kind.is_some() {
            return kind;
        }
    }
    if names_cmd_exe(program) {
        return Some(ErrorKind::CmdExe);
    }
    if names_batch_file(program) {
        return Some(ErrorKind::BatchFile);
    }
    for arg in args {
        let kind = match module {
            Module::Msvcrt => arg.contains('\0').then_some(ErrorKind::Nul),
            Module::Cmd => arg.chars().find_map(cmd_char),
            Module::PowerShell => powershell_arg(arg),
        };
        if kind.is_some() {
            return kind;
        }
    }
    None
}

fn powershell_arg(arg: &str) -> Option<ErrorKind> {
    if arg.is_empty() {
        return Some(ErrorKind::EmptyArgument);
    }
    let first = arg.chars().find_map(|c| match c {
        '\0' => Some(ErrorKind::Nul),
        '"' => Some(ErrorKind::QuoteInArgument),
        _ => None,
    });
    if first.is_some() {
        return first;
    }
    if arg == "--%" {
        return Some(ErrorKind::StopParsingToken);
    }
    let whitespace = arg.chars().any(|c| c.is_whitespace() || c == '\u{180e}');
    if whitespace && arg.ends_with('\\') {
        return Some(ErrorKind::TrailingBackslash);
    }
    None
}
