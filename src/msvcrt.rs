//! Command lines read by a program's C runtime.
//!
//! Use this module when the string becomes a program's command line directly,
//! with nothing in between. [`join`] gives a whole command line, for
//! `lpCommandLine` of `CreateProcessW` or a tool that passes the string to
//! `CreateProcess` unchanged. [`quote`] gives one argument, for example for
//! [`CommandExt::raw_arg`](https://doc.rust-lang.org/std/os/windows/process/trait.CommandExt.html#tymethod.raw_arg),
//! where Rust writes the program name itself.
//!
//! The program's C runtime splits the command line into `argv`. The output
//! follows the rules of the Microsoft C runtime since 2008 and of the Universal
//! C runtime, and never contains `""` inside a quoted section, the one place
//! where `CommandLineToArgvW`, the older `msvcrt.dll` and Rust's own parser
//! differ from them. All of them read it back the same way.
//!
//! - The program is always quoted. It may not be empty, contain `"`, be cmd.exe
//!   or name a batch file.
//! - An argument stays bare unless it is empty or contains whitespace, `"`,
//!   `*` or `?`. Quoting `*` and `?` is harmless, and stops wildcard expansion
//!   in runtimes that skip quoted arguments (such as `msvcrt.dll`, used by
//!   MinGW programs). Programs linked with the Universal C runtime's
//!   `setargv.obj` expand wildcards even in quoted arguments, which no quoting
//!   can prevent.
//! - Only NUL is refused in arguments.
//!
//! ```
//! use winquote::msvcrt;
//!
//! let line = msvcrt::join(r"C:\Program Files\Tool\tool.exe", ["--name", "a b", r#"say "hi""#])?;
//! assert_eq!(line, r#""C:\Program Files\Tool\tool.exe" --name "a b" "say \"hi\"""#);
//! # Ok::<(), winquote::Error>(())
//! ```

use crate::error::{Error, ErrorKind, Position};
use crate::program;

/// Quotes one argument for a program's C runtime.
///
/// The result reads back as exactly `arg` when it follows the program name on
/// a command line.
///
/// # Errors
///
/// [`ErrorKind::Nul`] if `arg` contains NUL.
///
/// # Examples
///
/// ```
/// use winquote::msvcrt;
///
/// assert_eq!(msvcrt::quote("plain")?, "plain");
/// assert_eq!(msvcrt::quote("two words")?, r#""two words""#);
/// assert_eq!(msvcrt::quote(r"C:\dir with space\")?, r#""C:\dir with space\\""#);
/// assert_eq!(msvcrt::quote("")?, r#""""#);
/// # Ok::<(), winquote::Error>(())
/// ```
pub fn quote(arg: &str) -> Result<String, Error> {
    check_arg(arg)?;
    let mut out = String::with_capacity(arg.len() + 2);
    push_token(&mut out, arg);
    Ok(out)
}

/// Builds a command line that starts `program` with exactly `args`.
///
/// # Errors
///
/// - [`ErrorKind::EmptyProgram`], [`ErrorKind::QuoteInProgram`],
///   [`ErrorKind::CmdExe`] or [`ErrorKind::BatchFile`] for the program.
/// - [`ErrorKind::Nul`] for the program or an argument.
///
/// [`Error::position`] tells which input was refused.
///
/// # Examples
///
/// ```
/// use winquote::msvcrt;
///
/// let line = msvcrt::join(r"C:\Users\alice\bin\tool.exe", ["--out", r"C:\Temp\my file.txt"])?;
/// assert_eq!(line, r#""C:\Users\alice\bin\tool.exe" --out "C:\Temp\my file.txt""#);
/// # Ok::<(), winquote::Error>(())
/// ```
pub fn join<I>(program: &str, args: I) -> Result<String, Error>
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    program::check(program, nul)?;
    let mut out = String::with_capacity(program.len() + 2);
    out.push('"');
    out.push_str(program);
    out.push('"');
    for (index, arg) in args.into_iter().enumerate() {
        let arg = arg.as_ref();
        check_arg(arg).map_err(|error| error.at(Position::Argument(index)))?;
        out.push(' ');
        push_token(&mut out, arg);
    }
    Ok(out)
}

fn nul(c: char) -> Option<ErrorKind> {
    (c == '\0').then_some(ErrorKind::Nul)
}

fn check_arg(arg: &str) -> Result<(), Error> {
    program::first_refused(arg, nul)
}

/// Whether `arg` must be quoted to read back unchanged.
pub(crate) fn needs_quotes(arg: &str) -> bool {
    arg.is_empty()
        || arg
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '"' | '*' | '?'))
}

/// Appends the C runtime token for `arg`. The caller has checked `arg`.
pub(crate) fn push_token(out: &mut String, arg: &str) {
    if !needs_quotes(arg) {
        out.push_str(arg);
        return;
    }
    out.push('"');
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                // n backslashes before a quote become 2n + 1, and the quote is escaped.
                push_backslashes(out, backslashes * 2 + 1);
                out.push('"');
                backslashes = 0;
            }
            _ => {
                push_backslashes(out, backslashes);
                out.push(c);
                backslashes = 0;
            }
        }
    }
    // Backslashes before the closing quote are doubled.
    push_backslashes(out, backslashes * 2);
    out.push('"');
}

fn push_backslashes(out: &mut String, count: usize) {
    out.extend(core::iter::repeat_n('\\', count));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn q(arg: &str) -> String {
        quote(arg).unwrap()
    }

    #[test]
    fn bare_arguments() {
        assert_eq!(q("abc"), "abc");
        assert_eq!(q(r"C:\dir\"), r"C:\dir\");
        assert_eq!(q(r"a\\b"), r"a\\b");
        assert_eq!(q("a&b|c<d>e^f%g!h"), "a&b|c<d>e^f%g!h");
        assert_eq!(q("日本語"), "日本語");
    }

    #[test]
    fn quoted_arguments() {
        assert_eq!(q(""), r#""""#);
        assert_eq!(q(" "), r#"" ""#);
        assert_eq!(q("  a "), r#""  a ""#);
        assert_eq!(q("a b"), r#""a b""#);
        assert_eq!(q("a\tb"), "\"a\tb\"");
        assert_eq!(q("a\u{3000}b"), "\"a\u{3000}b\"");
        assert_eq!(q("a\u{a0}b"), "\"a\u{a0}b\"");
        assert_eq!(q("*.txt"), r#""*.txt""#);
        assert_eq!(q("a?"), r#""a?""#);
    }

    #[test]
    fn quotes_and_backslashes() {
        assert_eq!(q(r#"a"b"#), r#""a\"b""#);
        assert_eq!(q(r#"""#), r#""\"""#);
        assert_eq!(q(r#"a\"b"#), r#""a\\\"b""#);
        assert_eq!(q(r#"a\\"b"#), r#""a\\\\\"b""#);
        assert_eq!(q(r"C:\my dir\"), r#""C:\my dir\\""#);
        assert_eq!(q(r"C:\my dir\\"), r#""C:\my dir\\\\""#);
        assert_eq!(q(r#"a\b c"#), r#""a\b c""#);
        assert_eq!(q(r#"end""#), r#""end\"""#);
    }

    #[test]
    fn nul_is_refused() {
        let error = quote("a\0b").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Nul);
        assert_eq!(error.offset(), Some(1));
        assert_eq!(error.position(), None);
    }

    #[test]
    fn join_quotes_the_program_and_the_arguments() {
        assert_eq!(
            join(r"C:\Program Files\x.exe", ["a b", "c"]).unwrap(),
            r#""C:\Program Files\x.exe" "a b" c"#
        );
        assert_eq!(join("x", Vec::<&str>::new()).unwrap(), r#""x""#);
        assert_eq!(join("x", [String::from("")]).unwrap(), r#""x" """#);
    }

    #[test]
    fn join_reports_positions() {
        let error = join("x", ["ok", "a\0"]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Nul);
        assert_eq!(error.position(), Some(Position::Argument(1)));

        for (program, kind) in [
            ("", ErrorKind::EmptyProgram),
            ("a\"b", ErrorKind::QuoteInProgram),
            ("a\0b", ErrorKind::Nul),
            ("x.bat", ErrorKind::BatchFile),
        ] {
            let error = join(program, ["a"]).unwrap_err();
            assert_eq!(error.kind(), kind, "{program:?}");
            assert_eq!(error.position(), Some(Position::Program));
        }
    }
}
