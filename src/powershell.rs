//! PowerShell code that starts a program.
//!
//! Use this module when PowerShell reads the string as code: a tool that runs
//! `powershell -Command <string>` or `pwsh -Command <string>` (many hook
//! runners on Windows), or a line in a script. [`join`] returns
//! `& '<program>' '<arg>' ...` (with a longer program part when the path has
//! wildcard characters, see below), which starts the program so that the program's
//! C runtime reads exactly the given arguments, in Windows PowerShell 5.1 and
//! in PowerShell 7, whatever `$PSNativeCommandArgumentPassing` is set to.
//!
//! # How the string is built
//!
//! - `&` is the call operator. Without it, a line that starts with a quoted
//!   path is an expression and the arguments after it are a parser error.
//! - Every string is a single-quoted literal, in which PowerShell expands
//!   nothing (`$`, `` ` `` and `%` are plain characters); `'` is doubled.
//! - PowerShell reads the program after `&` as a wildcard pattern. Windows
//!   PowerShell 5.1 then fails to start a path such as `C:\a[]b\x.exe` and
//!   starts `C:\q1\x.exe` when given `C:\q[1]\x.exe`; PowerShell 7 may start
//!   another matching file when the named one is missing. A program that
//!   contains `[`, `]`, `` ` ``, `*` or `?` is therefore written as code that
//!   picks its spelling by version: the pattern with each of those characters
//!   escaped by a backtick for 5.1, `Get-Item -LiteralPath` for 7. Either way
//!   exactly the named file starts, or nothing does:
//!
//!   ```text
//!   & $(if ($PSVersionTable.PSVersion.Major -lt 6) {'C:\q`[1`]\x.exe'} else {Microsoft.PowerShell.Management\Get-Item -LiteralPath 'C:\q[1]\x.exe'}) 'a'
//!   ```
//!
//!   Arguments are not read as patterns, so `[`, `*` and `?` in them stay
//!   as they are.
//! - The output contains only printable ASCII. A string with any other
//!   character (non-ASCII, tab, line feed) becomes a subexpression such as
//!   `$('caf'+[char]0x00E9)`. Windows PowerShell 5.1 reads a script file without
//!   a byte order mark in the ANSI code page, where the UTF-8 bytes of a
//!   character like `Ñ` include `‘`, which PowerShell treats as a single quote;
//!   plain ASCII reads the same in every code page.
//! - Each token from [`quote`] is meant to be one whole argument. To pass
//!   `--name=value`, quote the whole `--name=value` rather than gluing
//!   `--name=` to a quoted value.
//!
//! # Refused arguments
//!
//! PowerShell then builds the program's command line from the values, and
//! that step differs by version: Windows PowerShell 5.1 (and PowerShell 7 with
//! `$PSNativeCommandArgumentPassing = 'Legacy'`) neither escapes nor keeps
//! everything. Only values that every version passes the same way are
//! accepted:
//!
//! - an empty argument is refused ([`ErrorKind::EmptyArgument`]): 5.1 drops it;
//! - `"` is refused ([`ErrorKind::QuoteInArgument`]): 5.1 passes it unescaped;
//! - an argument that contains whitespace and ends with `\` is refused
//!   ([`ErrorKind::TrailingBackslash`]): 5.1 does not escape the backslash, so
//!   the argument runs into the next one;
//! - an argument equal to `--%` is refused ([`ErrorKind::StopParsingToken`]):
//!   PowerShell takes it as the stop-parsing token even when quoted, drops it,
//!   and passes every later argument without quotes;
//! - NUL is refused ([`ErrorKind::Nul`]).
//!
//! The program also may not be empty, contain `"`, be cmd.exe or name a batch
//! file. Use a full path: a bare name may resolve to an alias or a function
//! first.
//!
//! PowerShell's exit code after `-Command` is 1 when the program fails, not the
//! program's own exit code. To pass it through, append
//! `; if ($?) { exit 0 }; if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1`:
//! 0 on success, the program's own code when it is not 0, and 1 when the
//! program did not start. (`; exit $LASTEXITCODE` alone exits with 0 when the
//! program did not start, because `$LASTEXITCODE` is then empty.)
//!
//! ```
//! use winquote::powershell;
//!
//! let code = powershell::join(r"C:\Users\alice\bin\tool.exe", ["hook", "pre-commit"])?;
//! assert_eq!(code, r"& 'C:\Users\alice\bin\tool.exe' 'hook' 'pre-commit'");
//! let command =
//!     format!("{code}; if ($?) {{ exit 0 }}; if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}; exit 1");
//! # let _ = command;
//! # Ok::<(), winquote::Error>(())
//! ```
//!
//! [`ErrorKind::EmptyArgument`]: crate::ErrorKind::EmptyArgument
//! [`ErrorKind::QuoteInArgument`]: crate::ErrorKind::QuoteInArgument
//! [`ErrorKind::TrailingBackslash`]: crate::ErrorKind::TrailingBackslash
//! [`ErrorKind::StopParsingToken`]: crate::ErrorKind::StopParsingToken
//! [`ErrorKind::Nul`]: crate::ErrorKind::Nul

use core::fmt::Write as _;

use crate::error::{Error, ErrorKind, Position};
use crate::program;

/// Quotes one argument of a program started from PowerShell.
///
/// # Errors
///
/// [`ErrorKind::EmptyArgument`], [`ErrorKind::QuoteInArgument`],
/// [`ErrorKind::TrailingBackslash`], [`ErrorKind::StopParsingToken`] or
/// [`ErrorKind::Nul`].
///
/// # Examples
///
/// ```
/// use winquote::powershell;
///
/// assert_eq!(powershell::quote("plain")?, "'plain'");
/// assert_eq!(powershell::quote("it's $HOME")?, "'it''s $HOME'");
/// assert_eq!(powershell::quote("café")?, "$('caf'+[char]0x00E9)");
/// assert_eq!(powershell::quote("").unwrap_err().kind(), winquote::ErrorKind::EmptyArgument);
/// # Ok::<(), winquote::Error>(())
/// ```
pub fn quote(arg: &str) -> Result<String, Error> {
    check_arg(arg)?;
    let mut out = String::with_capacity(arg.len() + 2);
    push_string(&mut out, arg);
    Ok(out)
}

/// Builds PowerShell code that starts `program` with exactly `args`.
///
/// # Errors
///
/// - [`ErrorKind::EmptyProgram`], [`ErrorKind::QuoteInProgram`],
///   [`ErrorKind::CmdExe`], [`ErrorKind::BatchFile`] or [`ErrorKind::Nul`] for
///   the program.
/// - The errors of [`quote`] for an argument.
///
/// [`Error::position`] tells which input was refused.
///
/// # Examples
///
/// ```
/// use winquote::powershell;
///
/// let code = powershell::join(r"C:\Users\o'brien\$tools\tool.exe", ["--name", "a b"])?;
/// assert_eq!(code, r"& 'C:\Users\o''brien\$tools\tool.exe' '--name' 'a b'");
///
/// // A program with wildcard characters picks its spelling by version.
/// let code = powershell::join(r"C:\tools[1]\tool.exe", ["[x]"])?;
/// assert_eq!(
///     code,
///     r"& $(if ($PSVersionTable.PSVersion.Major -lt 6) {'C:\tools`[1`]\tool.exe'} else {Microsoft.PowerShell.Management\Get-Item -LiteralPath 'C:\tools[1]\tool.exe'}) '[x]'"
/// );
/// # Ok::<(), winquote::Error>(())
/// ```
pub fn join<I>(program: &str, args: I) -> Result<String, Error>
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    program::check(program, |c| (c == '\0').then_some(ErrorKind::Nul))?;
    let mut out = String::with_capacity(program.len() + 4);
    out.push_str("& ");
    push_program(&mut out, program);
    for (index, arg) in args.into_iter().enumerate() {
        let arg = arg.as_ref();
        check_arg(arg).map_err(|error| error.at(Position::Argument(index)))?;
        out.push(' ');
        push_string(&mut out, arg);
    }
    Ok(out)
}

/// Order: empty, the first refused character, `--%`, trailing backslash.
fn check_arg(arg: &str) -> Result<(), Error> {
    if arg.is_empty() {
        return Err(Error::new(ErrorKind::EmptyArgument));
    }
    program::first_refused(arg, |c| match c {
        '\0' => Some(ErrorKind::Nul),
        '"' => Some(ErrorKind::QuoteInArgument),
        _ => None,
    })?;
    if arg == "--%" {
        return Err(Error::new(ErrorKind::StopParsingToken));
    }
    if arg.ends_with('\\') && arg.chars().any(is_net_whitespace) {
        return Err(Error::at_char(
            ErrorKind::TrailingBackslash,
            arg.len() - 1,
            '\\',
        ));
    }
    Ok(())
}

/// Whether .NET's `char.IsWhiteSpace` may be true for `c`, in any version
/// PowerShell runs on.
///
/// That is the Unicode `White_Space` property, plus U+180E, which was a space
/// separator before Unicode 6.3 and may still count as one in the .NET
/// Framework under Windows PowerShell 5.1.
fn is_net_whitespace(c: char) -> bool {
    c.is_whitespace() || c == '\u{180e}'
}

/// The characters of PowerShell's wildcard patterns, the escape character
/// `` ` `` included. `*` and `?` cannot be in a Windows file name, but `?` is in
/// the `\\?\` prefix.
const WILDCARD: [char; 5] = ['[', ']', '`', '*', '?'];

/// Appends the program after `&`.
///
/// PowerShell reads a path after `&` as a wildcard pattern. Windows PowerShell
/// 5.1 always does, so a path it cannot parse as a pattern (`a[]b`, an unclosed
/// `[`) fails to start and a path that matches another file (`q[1]` matches
/// `q1`) starts that file; given the pattern with every wildcard character
/// escaped by a backtick, it starts exactly the named file. PowerShell 7 reads
/// the path literally and never removes the escapes, but when no file has
/// that path it reads it as a pattern and may start another file;
/// `Get-Item -LiteralPath` fails instead. A path with a wildcard character
/// therefore becomes code that picks one of the two by version:
///
/// ```text
/// $(if ($PSVersionTable.PSVersion.Major -lt 6) {'C:\q`[1`]\x.exe'} else {Microsoft.PowerShell.Management\Get-Item -LiteralPath 'C:\q[1]\x.exe'})
/// ```
///
/// `Get-Item` is module-qualified so that an alias or a function of that name
/// is not used.
fn push_program(out: &mut String, program: &str) {
    if !program.contains(WILDCARD) {
        push_string(out, program);
        return;
    }
    let mut escaped = String::with_capacity(program.len() + 8);
    for c in program.chars() {
        if WILDCARD.contains(&c) {
            escaped.push('`');
        }
        escaped.push(c);
    }
    out.push_str("$(if ($PSVersionTable.PSVersion.Major -lt 6) {");
    push_string(out, &escaped);
    out.push_str("} else {Microsoft.PowerShell.Management\\Get-Item -LiteralPath ");
    push_string(out, program);
    out.push_str("})");
}

/// Printable ASCII, the only characters written as they are.
fn is_plain(c: char) -> bool {
    (' '..='~').contains(&c)
}

/// Appends `s` as a PowerShell expression made only of printable ASCII: a
/// single-quoted literal, or a subexpression `$(…)` concatenating literals and
/// `[char]0xXXXX` (one per UTF-16 code unit). The concatenation always starts
/// with a literal, so that `+` joins strings (`[char] + [char]` would add
/// numbers). `$(…)` rather than `(…)`: text glued in front of a subexpression
/// stays one argument (`--x=$(…)`), while `--x=(…)` would be two.
fn push_string(out: &mut String, s: &str) {
    if s.chars().all(is_plain) {
        push_literal(out, s);
        return;
    }
    out.push_str("$(");
    let mut run_start = 0;
    let mut started = false;
    for (index, c) in s.char_indices() {
        if is_plain(c) {
            continue;
        }
        let run = &s[run_start..index];
        if !run.is_empty() || !started {
            if started {
                out.push('+');
            }
            push_literal(out, run);
            started = true;
        }
        for unit in c.encode_utf16(&mut [0; 2]) {
            // Writing to a String cannot fail.
            let _ = write!(out, "+[char]0x{unit:04X}");
        }
        run_start = index + c.len_utf8();
    }
    let run = &s[run_start..];
    if !run.is_empty() {
        out.push('+');
        push_literal(out, run);
    }
    out.push(')');
}

/// Appends printable ASCII `s` as a single-quoted literal.
fn push_literal(out: &mut String, s: &str) {
    debug_assert!(s.chars().all(is_plain));
    out.push('\'');
    for c in s.chars() {
        out.push(c);
        if c == '\'' {
            out.push(c);
        }
    }
    out.push('\'');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn q(arg: &str) -> String {
        quote(arg).unwrap()
    }

    #[track_caller]
    fn refused_kind(arg: &str) -> ErrorKind {
        quote(arg).unwrap_err().kind()
    }

    #[test]
    fn single_quoted_literals() {
        assert_eq!(q("abc"), "'abc'");
        assert_eq!(q("a b"), "'a b'");
        assert_eq!(q(" "), "' '");
        assert_eq!(q("$x `y %z% !w"), "'$x `y %z% !w'");
        assert_eq!(q(r"C:\dir\"), r"'C:\dir\'");
        assert_eq!(q("--%x"), "'--%x'");
        assert_eq!(q("--"), "'--'");
        assert_eq!(q("-x:y z"), "'-x:y z'");
        assert_eq!(q("it's"), "'it''s'");
        assert_eq!(q("'"), "''''");
    }

    #[test]
    fn other_characters_become_char_casts() {
        assert_eq!(q("café"), "$('caf'+[char]0x00E9)");
        assert_eq!(q("é"), "$(''+[char]0x00E9)");
        assert_eq!(q("éa"), "$(''+[char]0x00E9+'a')");
        assert_eq!(q("a\nb"), "$('a'+[char]0x000A+'b')");
        assert_eq!(q("\t"), "$(''+[char]0x0009)");
        assert_eq!(q("a\u{7f}"), "$('a'+[char]0x007F)");
        assert_eq!(q("日本"), "$(''+[char]0x65E5+[char]0x672C)");
        assert_eq!(q("\u{1f600}"), "$(''+[char]0xD83D+[char]0xDE00)");
        assert_eq!(q("a\u{2019}'b"), "$('a'+[char]0x2019+'''b')");
        for c in ['\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}'] {
            assert_eq!(
                q(&format!("{c}")),
                format!("$(''+[char]0x{:04X})", c as u32)
            );
        }
    }

    #[test]
    fn output_is_printable_ascii() {
        for arg in [
            "Ñ;calc;#",
            "ぁe",
            "a\u{2019}b",
            "\u{ff02}x",
            "a\r\nb",
            "x\u{a0}y",
        ] {
            let code = q(arg);
            assert!(code.chars().all(is_plain), "{code:?}");
        }
        let code = join("C:\\Users\\\u{5c71}\u{7530}\\x.exe", ["\u{1f600}"]).unwrap();
        assert_eq!(
            code,
            r"& $('C:\Users\'+[char]0x5C71+[char]0x7530+'\x.exe') $(''+[char]0xD83D+[char]0xDE00)"
        );
    }

    #[test]
    fn refused_arguments() {
        assert_eq!(refused_kind(""), ErrorKind::EmptyArgument);
        assert_eq!(refused_kind(r#"a"b"#), ErrorKind::QuoteInArgument);
        assert_eq!(quote(r#"a"b"#).unwrap_err().offset(), Some(1));
        assert_eq!(refused_kind("--%"), ErrorKind::StopParsingToken);
        assert_eq!(refused_kind(r"C:\my dir\"), ErrorKind::TrailingBackslash);
        assert_eq!(refused_kind("a\u{a0}b\\"), ErrorKind::TrailingBackslash);
        assert_eq!(refused_kind("a\u{3000}b\\"), ErrorKind::TrailingBackslash);
        assert_eq!(refused_kind("a\u{180e}b\\"), ErrorKind::TrailingBackslash);
        assert_eq!(refused_kind("\t\\"), ErrorKind::TrailingBackslash);
        assert_eq!(refused_kind("a\0"), ErrorKind::Nul);
        // The first refused character is reported.
        assert_eq!(refused_kind("a\0\""), ErrorKind::Nul);
        assert_eq!(refused_kind("a\"\0"), ErrorKind::QuoteInArgument);
    }

    #[test]
    fn join_uses_the_call_operator() {
        assert_eq!(
            join(r"C:\Users\alice\bin\tool.exe", ["codex-hook", "guard"]).unwrap(),
            r"& 'C:\Users\alice\bin\tool.exe' 'codex-hook' 'guard'"
        );
        assert_eq!(
            join(r"C:\Users\o'brien\x.exe", Vec::<&str>::new()).unwrap(),
            r"& 'C:\Users\o''brien\x.exe'"
        );
        assert_eq!(
            join(r"C:\a%b!c$d\x.exe", ["%PATH%", "!x!"]).unwrap(),
            r"& 'C:\a%b!c$d\x.exe' '%PATH%' '!x!'"
        );
    }

    #[test]
    fn join_picks_the_program_by_version_when_it_has_wildcards() {
        const V5: &str = "$(if ($PSVersionTable.PSVersion.Major -lt 6) {";
        const V7: &str = "} else {Microsoft.PowerShell.Management\\Get-Item -LiteralPath ";
        assert_eq!(
            join(r"C:\q[1]\x.exe", ["a[b]", "*"]).unwrap(),
            format!(r"& {V5}'C:\q`[1`]\x.exe'{V7}'C:\q[1]\x.exe'}}) 'a[b]' '*'")
        );
        assert_eq!(
            join(r"C:\o'b`r\a[]b x[y\x.exe", Vec::<&str>::new()).unwrap(),
            format!(r"& {V5}'C:\o''b``r\a`[`]b x`[y\x.exe'{V7}'C:\o''b`r\a[]b x[y\x.exe'}})")
        );
        assert_eq!(
            join("C:\\caf\u{e9}]\\x.exe", ["a"]).unwrap(),
            format!(
                r"& {V5}$('C:\caf'+[char]0x00E9+'`]\x.exe'){V7}$('C:\caf'+[char]0x00E9+']\x.exe')}}) 'a'"
            )
        );
        assert_eq!(
            join(r"\\?\C:\x.exe", ["a"]).unwrap(),
            format!(r"& {V5}'\\`?\C:\x.exe'{V7}'\\?\C:\x.exe'}}) 'a'")
        );
        // Without wildcard characters the program stays a plain literal, and
        // arguments are never escaped.
        assert_eq!(
            join(r"C:\a{b}~\x.exe", ["[a]", "`"]).unwrap(),
            r"& 'C:\a{b}~\x.exe' '[a]' '`'"
        );
    }

    #[test]
    fn join_reports_positions() {
        let error = join("x.exe", ["a", ""]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::EmptyArgument);
        assert_eq!(error.position(), Some(Position::Argument(1)));

        let error = join("x.cmd", ["a"]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::BatchFile);
        assert_eq!(error.position(), Some(Position::Program));

        let error = join("cmd", ["/c", "x"]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::CmdExe);

        // A program may end with a backslash or contain spaces: argv[0] is not
        // passed through PowerShell's argument stage.
        assert!(join(r"C:\a b\x.exe", ["a"]).is_ok());
    }
}
