//! Command lines read by cmd.exe, which then starts a program.
//!
//! Use this module when cmd.exe reads the string as a command: a tool that runs
//! `cmd.exe /c <string>` (`_wsystem()`, many build tools and hook runners) or
//! a line in a batch file. [`join`] returns a string that starts the program
//! so that the program's C runtime reads exactly the given arguments. Hand the
//! string over as UTF-16 (`_wsystem`, `CreateProcessW`); the ANSI `system()`
//! needs the string converted to the ANSI code page without best-fit mapping.
//!
//! The string works in every way cmd.exe is commonly handed a command:
//! `cmd.exe /d /s /c "<S>"`, `cmd.exe /d /c "<S>"`, `cmd.exe /d /c <S>` and
//! `cmd.exe /d /s /c <S>`, after `&&`, inside a parenthesized block, with
//! delayed expansion or command extensions on or off, and as a line in a batch
//! file.
//!
//! # cmd.exe must read the string exactly once
//!
//! Carets escape one reading. Where cmd.exe reads a command twice, the second
//! reading sees the special characters unescaped, so these are outside the
//! guarantee:
//!
//! - a parenthesized block on either side of a pipe (`(<S>) | more`), which
//!   cmd.exe hands to a new cmd.exe;
//! - the command of `for /f ... in ('<S>')`;
//! - `<S>` as the argument of another `cmd /c` (in a batch file or elsewhere).
//!
//! A batch file must be saved in the code page cmd.exe reads it with (or as
//! UTF-8 after `chcp 65001`), and the string must not be converted to an ANSI
//! code page with best-fit mapping: a misread byte or a best-fit character such
//! as `＆` can become an operator.
//!
//! # How the string is built
//!
//! `@"<program>" <arg> <arg> ...`
//!
//! - The leading `@` keeps the string from starting with `"`. When a line after
//!   `/c` starts with `"`, cmd.exe may strip that quote and the last quote of the
//!   line, which exposes `&`, `(` or `)` in the program path. cmd.exe removes the
//!   `@` itself and does not pass it on.
//! - The program is inside cmd.exe quotes, where `& | < > ( ) ^` are literal. A
//!   quoted name is looked up only as an external program, never as a cmd.exe
//!   built-in such as `echo`.
//! - Each argument is first quoted for the C runtime (as
//!   [`msvcrt::quote`] does), then every
//!   `^ & | < > ( ) "` in it gets a `^` in front. Because `"` is escaped too,
//!   cmd.exe never sees a quoted section in the arguments, so every special
//!   character is escaped by its `^`. cmd.exe removes the carets and hands the
//!   C runtime form to the program.
//!
//! # Refused characters
//!
//! In the program and in every argument:
//!
//! - `%` ([`ErrorKind::Percent`]): cmd.exe expands `%name%` first, inside quotes
//!   too. `^%` fails inside quotes, `%%` works only in batch files, and tricks
//!   such as `%cd:~,%` depend on command extensions.
//! - `!` ([`ErrorKind::Exclamation`]): expanded as `!name!` when delayed
//!   expansion is on (`/v:on` or the registry), which the string cannot know.
//! - Control characters other than tab ([`ErrorKind::ControlCharacter`]): a line
//!   feed ends the command, a carriage return is dropped, and Ctrl-Z ends a line
//!   in a batch file.
//! - NUL ([`ErrorKind::Nul`]).
//!
//! The program also may not be empty, contain `"`, be cmd.exe or name a batch
//! file. If you need `%` or `!`, use the [`powershell`](crate::powershell) or
//! [`msvcrt`] module instead.
//!
//! A line or token longer than 8,189 bytes is refused ([`ErrorKind::TooLong`]):
//! cmd.exe takes at most 8,191 characters per command line (two are kept for
//! the quotes of `/s /c "<line>"`), refuses longer `/c` lines, and may split a
//! longer line in a batch file, running the rest as a command. Text you add
//! around the line must keep it within that limit.
//!
//! ```
//! use winquote::cmd;
//!
//! let line = cmd::join(r"C:\Users\alice&bob\bin\tool.exe", ["hook", "two words", "a&b"])?;
//! assert_eq!(line, r#"@"C:\Users\alice&bob\bin\tool.exe" hook ^"two words^" a^&b"#);
//!
//! // Pass it to cmd.exe, for example: cmd.exe /d /s /c "<line>"
//! let command_line = format!(r#"cmd.exe /d /s /c "{line}""#);
//! # let _ = command_line;
//! # Ok::<(), winquote::Error>(())
//! ```
//!
//! [`ErrorKind::Percent`]: crate::ErrorKind::Percent
//! [`ErrorKind::Exclamation`]: crate::ErrorKind::Exclamation
//! [`ErrorKind::ControlCharacter`]: crate::ErrorKind::ControlCharacter
//! [`ErrorKind::Nul`]: crate::ErrorKind::Nul
//! [`ErrorKind::TooLong`]: crate::ErrorKind::TooLong

use crate::error::{Error, ErrorKind, Position};
use crate::{msvcrt, program};

/// The longest output, in UTF-8 bytes: cmd.exe's 8,191 characters, less the
/// two quotes of `/s /c "<line>"`. UTF-8 is never shorter than the line in
/// UTF-16 code units or in the bytes of any code page a batch file may use.
const MAX_LEN: usize = 8_189;

/// Quotes one argument for cmd.exe and the program's C runtime.
///
/// The token must be placed outside cmd.exe quotes, as [`join`] does.
///
/// # Errors
///
/// [`ErrorKind::Percent`], [`ErrorKind::Exclamation`],
/// [`ErrorKind::ControlCharacter`], [`ErrorKind::Nul`] or
/// [`ErrorKind::TooLong`].
///
/// # Examples
///
/// ```
/// use winquote::cmd;
///
/// assert_eq!(cmd::quote("plain")?, "plain");
/// assert_eq!(cmd::quote("a&b")?, "a^&b");
/// assert_eq!(cmd::quote("two words")?, r#"^"two words^""#);
/// assert_eq!(cmd::quote("100%").unwrap_err().kind(), winquote::ErrorKind::Percent);
/// # Ok::<(), winquote::Error>(())
/// ```
pub fn quote(arg: &str) -> Result<String, Error> {
    check(arg)?;
    let mut out = String::with_capacity(arg.len() + 4);
    push_token(&mut out, arg);
    if out.len() > MAX_LEN {
        return Err(Error::new(ErrorKind::TooLong));
    }
    Ok(out)
}

/// Builds a command line for cmd.exe that starts `program` with exactly
/// `args`.
///
/// # Errors
///
/// - [`ErrorKind::EmptyProgram`], [`ErrorKind::QuoteInProgram`],
///   [`ErrorKind::CmdExe`] or [`ErrorKind::BatchFile`] for the program.
/// - [`ErrorKind::Percent`], [`ErrorKind::Exclamation`],
///   [`ErrorKind::ControlCharacter`] or [`ErrorKind::Nul`] for the program or
///   an argument.
/// - [`ErrorKind::TooLong`] for the input that makes the line longer than
///   8,189 bytes.
///
/// [`Error::position`] tells which input was refused.
///
/// # Examples
///
/// ```
/// use winquote::cmd;
///
/// let line = cmd::join(r"C:\Tools (x86)\tool.exe", ["--title", "Q&A (draft)"])?;
/// assert_eq!(line, r#"@"C:\Tools (x86)\tool.exe" --title ^"Q^&A ^(draft^)^""#);
/// # Ok::<(), winquote::Error>(())
/// ```
pub fn join<I>(program: &str, args: I) -> Result<String, Error>
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    program::check(program, refused)?;
    let mut out = String::with_capacity(program.len() + 3);
    out.push_str("@\"");
    out.push_str(program);
    out.push('"');
    if out.len() > MAX_LEN {
        return Err(Error::new(ErrorKind::TooLong).at(Position::Program));
    }
    for (index, arg) in args.into_iter().enumerate() {
        let arg = arg.as_ref();
        check(arg).map_err(|error| error.at(Position::Argument(index)))?;
        out.push(' ');
        push_token(&mut out, arg);
        if out.len() > MAX_LEN {
            return Err(Error::new(ErrorKind::TooLong).at(Position::Argument(index)));
        }
    }
    Ok(out)
}

/// The characters cmd.exe cannot be given reliably.
fn refused(c: char) -> Option<ErrorKind> {
    match c {
        '\0' => Some(ErrorKind::Nul),
        '%' => Some(ErrorKind::Percent),
        '!' => Some(ErrorKind::Exclamation),
        '\t' => None,
        '\u{1}'..='\u{1f}' => Some(ErrorKind::ControlCharacter),
        _ => None,
    }
}

fn check(arg: &str) -> Result<(), Error> {
    program::first_refused(arg, refused)
}

/// Appends the caret-escaped C runtime token for `arg`. The caller has checked
/// `arg`.
fn push_token(out: &mut String, arg: &str) {
    let mut token = String::with_capacity(arg.len() + 2);
    msvcrt::push_token(&mut token, arg);
    for c in token.chars() {
        if matches!(c, '^' | '&' | '|' | '<' | '>' | '(' | ')' | '"') {
            out.push('^');
        }
        out.push(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn q(arg: &str) -> String {
        quote(arg).unwrap()
    }

    #[track_caller]
    fn refused_kind(arg: &str) -> (ErrorKind, Option<usize>, Option<char>) {
        let error = quote(arg).unwrap_err();
        (error.kind(), error.offset(), error.character())
    }

    #[test]
    fn bare_and_caret_escaped_arguments() {
        assert_eq!(q("abc"), "abc");
        assert_eq!(q("a&b"), "a^&b");
        assert_eq!(q("^"), "^^");
        assert_eq!(q("(x)"), "^(x^)");
        assert_eq!(q("<>|"), "^<^>^|");
        assert_eq!(q("a,b;c=d"), "a,b;c=d");
        assert_eq!(q("@x"), "@x");
        assert_eq!(q(r"C:\dir\"), r"C:\dir\");
    }

    #[test]
    fn quoted_arguments_escape_the_quotes() {
        assert_eq!(q(""), r#"^"^""#);
        assert_eq!(q(" "), r#"^" ^""#);
        assert_eq!(q("a b"), r#"^"a b^""#);
        assert_eq!(q("a\tb"), "^\"a\tb^\"");
        assert_eq!(q("a b&c"), r#"^"a b^&c^""#);
        assert_eq!(q(r#"a"b"#), r#"^"a\^"b^""#);
        assert_eq!(q(r"C:\my dir\"), r#"^"C:\my dir\\^""#);
        assert_eq!(q("*.txt"), r#"^"*.txt^""#);
    }

    #[test]
    fn refused_characters() {
        assert_eq!(
            refused_kind("100%"),
            (ErrorKind::Percent, Some(3), Some('%'))
        );
        assert_eq!(
            refused_kind("hi!"),
            (ErrorKind::Exclamation, Some(2), Some('!'))
        );
        assert_eq!(
            refused_kind("a\nb"),
            (ErrorKind::ControlCharacter, Some(1), Some('\n'))
        );
        assert_eq!(refused_kind("a\rb").0, ErrorKind::ControlCharacter);
        assert_eq!(refused_kind("\u{1a}").0, ErrorKind::ControlCharacter);
        assert_eq!(refused_kind("\u{1}").0, ErrorKind::ControlCharacter);
        assert_eq!(refused_kind("a\0").0, ErrorKind::Nul);
        // The first refused character is reported.
        assert_eq!(refused_kind("!%").0, ErrorKind::Exclamation);
        // Delete and the C1 controls are not special to cmd.exe (U+0085 is
        // whitespace, so the C runtime token is quoted).
        assert_eq!(q("a\u{7f}"), "a\u{7f}");
        assert_eq!(q("a\u{85}"), "^\"a\u{85}^\"");
    }

    #[test]
    fn join_starts_with_an_at_sign_and_a_quoted_program() {
        assert_eq!(
            join(r"C:\Users\alice&bob\x.exe", ["codex-hook", "guard"]).unwrap(),
            r#"@"C:\Users\alice&bob\x.exe" codex-hook guard"#
        );
        assert_eq!(
            join(r"C:\a b\x.exe", ["x y", "a&b"]).unwrap(),
            r#"@"C:\a b\x.exe" ^"x y^" a^&b"#
        );
        assert_eq!(
            join(r"C:\a^b\x.exe", Vec::<&str>::new()).unwrap(),
            r#"@"C:\a^b\x.exe""#
        );
    }

    #[test]
    fn join_reports_positions() {
        let error = join(r"C:\100%\x.exe", ["a"]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Percent);
        assert_eq!(error.position(), Some(Position::Program));

        let error = join("x.exe", ["a", "b!"]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Exclamation);
        assert_eq!(error.position(), Some(Position::Argument(1)));

        let error = join(r"C:\x\run.cmd", ["a"]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::BatchFile);
    }

    #[test]
    fn lines_longer_than_cmd_accepts_are_refused() {
        // `@"x.exe"` is 8 bytes; a space and 8,180 bytes reach the limit.
        let fits = "a".repeat(MAX_LEN - 9);
        assert_eq!(join("x.exe", [fits.as_str()]).unwrap().len(), MAX_LEN);
        let error = join("x.exe", ["b", &format!("{fits}a")]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::TooLong);
        assert_eq!(error.position(), Some(Position::Argument(1)));

        let error = join(&format!(r"C:\{}\x.exe", "d".repeat(MAX_LEN)), ["a"]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::TooLong);
        assert_eq!(error.position(), Some(Position::Program));

        // Escaping counts: 4,095 `&` become 8,190 bytes.
        assert_eq!(quote(&"&".repeat(4_094)).unwrap().len(), 8_188);
        assert_eq!(
            quote(&"&".repeat(4_095)).unwrap_err().kind(),
            ErrorKind::TooLong
        );
        // Bytes, not characters: 2,730 CJK characters are 8,190 UTF-8 bytes.
        assert_eq!(quote(&"日".repeat(2_729)).unwrap().len(), 8_187);
        assert_eq!(
            quote(&"日".repeat(2_730)).unwrap_err().kind(),
            ErrorKind::TooLong
        );
    }
}
