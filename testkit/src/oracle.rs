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

/// Whether a program names a batch file: in the last path component, `.bat`
/// or `.cmd` followed only by dots and spaces up to the end or a `:`.
pub fn names_batch_file(program: &str) -> bool {
    let lower = program.to_ascii_lowercase();
    let mut component = lower.rsplit(['\\', '/']).next().unwrap_or("").to_owned();
    let drive = component.len() >= 2
        && component.as_bytes()[1] == b':'
        && component.as_bytes()[0].is_ascii_alphabetic()
        && !lower.contains(['\\', '/']);
    if drive {
        component.drain(..2);
    }
    for extension in [".bat", ".cmd"] {
        let mut from = 0;
        while let Some(found) = component[from..].find(extension) {
            let after = &component[from + found + extension.len()..];
            let rest = after.trim_start_matches(['.', ' ']);
            if rest.is_empty() || rest.starts_with(':') {
                return true;
            }
            from += found + 1;
        }
    }
    false
}

/// The error `join` must return, or `None` if it must succeed. Reports the
/// first problem: the program first (empty, then its first refused character,
/// then a batch file), then each argument in order.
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
