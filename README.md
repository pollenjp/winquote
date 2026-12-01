# winquote

[![crates.io](https://img.shields.io/crates/v/winquote.svg)](https://crates.io/crates/winquote)
[![docs.rs](https://img.shields.io/docsrs/winquote)](https://docs.rs/winquote)
[![CI](https://github.com/pollenjp/winquote/actions/workflows/ci.yml/badge.svg)](https://github.com/pollenjp/winquote/actions/workflows/ci.yml)

Build Windows command lines from a program and an argument array, for the
reader that will parse them: the program's C runtime, cmd.exe, or PowerShell.
When the crate cannot guarantee that the program receives exactly your
arguments, it returns an error instead of a string.

```rust
use winquote::{cmd, msvcrt, powershell};

fn main() -> Result<(), winquote::Error> {
    let program = r"C:\Users\alice&bob\bin\tool.exe";
    let args = ["hook", "pre commit"];

    assert_eq!(
        msvcrt::join(program, args)?,
        r#""C:\Users\alice&bob\bin\tool.exe" hook "pre commit""#
    );
    assert_eq!(
        cmd::join(program, args)?,
        r#"@"C:\Users\alice&bob\bin\tool.exe" hook ^"pre commit^""#
    );
    assert_eq!(
        powershell::join(program, args)?,
        r"& 'C:\Users\alice&bob\bin\tool.exe' 'hook' 'pre commit'"
    );
    Ok(())
}
```

## Why

On Windows a command line is a single string, and every reader splits it with
its own rules. A hook registered as

```text
cmd.exe /d /c "C:\Users\alice&bob\bin\tool.exe" hook
```

runs `bob\bin\tool.exe" hook` as a second command: when the line after `/c`
starts with a quote, cmd.exe may strip that quote and the last one. PowerShell
expands `$` in double quotes; cmd.exe expands `%name%` even inside quotes.
Quoting by hand for one reader breaks under another, and the failure mode is
command injection.

`winquote` builds the string for the reader you name. It has no dependencies.

## Which module

| The string is read by | Module | Output for `tool.exe` with `a b` and `x&y` |
| --- | --- | --- |
| the program itself: `lpCommandLine` of `CreateProcessW`, a tool that passes the string to `CreateProcess` unchanged (`quote` alone for `CommandExt::raw_arg`, where Rust writes the program) | `msvcrt` | `"tool.exe" "a b" x&y` |
| cmd.exe: `cmd.exe /c <string>`, `_wsystem()`, a line in a batch file | `cmd` | `@"tool.exe" ^"a b^" x^&y` |
| PowerShell: `powershell -Command <string>`, `pwsh -Command <string>`, a line in a script | `powershell` | `& 'tool.exe' 'a b' 'x&y'` |

Each module has two functions: `join(program, args)` builds the whole command
line, and `quote(arg)` quotes one argument (the piece `join` puts after the
program). Errors tell which input was refused, why, and where
(`Error::kind`, `Error::position`, `Error::offset`).

## What each module does and refuses

### `msvcrt`

The program's C runtime splits the command line into `argv`. The output
follows the rules of the Microsoft C runtime since 2008 and the Universal C
runtime, and avoids `""` inside quotes, the one spot where older runtimes,
`CommandLineToArgvW` and Rust's own parser differ, so all of them read it the
same way. Arguments with whitespace, `"`, `*` or `?` are quoted (quoting `*`
and `?` is harmless, and stops wildcard expansion in runtimes that skip quoted
arguments).

Refused: NUL anywhere.

### `cmd`

`@"<program>" <arg> ...`, where each argument is first quoted for the C runtime
and then every `^ & | < > ( ) "` in it gets a `^` in front. Because `"` is
escaped too, cmd.exe never sees a quoted section in the arguments, so each
special character is escaped by its caret. The leading `@` keeps the string
from starting with a quote, so it survives every common way of handing it to
cmd.exe: `cmd.exe /d /s /c "<string>"`, `cmd.exe /d /c "<string>"`,
`cmd.exe /d /c <string>` and `cmd.exe /d /s /c <string>`, with delayed
expansion or command extensions on or off, after `&&`, inside a parenthesized
block, and as a line in a batch file. The program is quoted, so it is always
looked up as an external program, never as a built-in like `echo`.

| Refused | Why |
| --- | --- |
| `%` | cmd.exe expands `%name%` before anything else, inside quotes too. `^%` fails inside quotes, `%%` works only in batch files, and `%cd:~,%` depends on command extensions. |
| `!` | Expanded as `!name!` when delayed expansion is on (`/v:on` or the registry), which a string cannot know. |
| control characters except tab | A line feed ends the command (in a batch file the rest runs as the next one), a carriage return is dropped, Ctrl-Z ends a batch line. |
| NUL | Ends the command line. |
| a line or token over 8,189 bytes | cmd.exe takes at most 8,191 characters per command line (two are kept for the quotes of `/s /c "<string>"`); it refuses longer `/c` lines and may split a longer batch line, running the rest as a command. |

If you need `%` or `!`, use `powershell` or `msvcrt`.

Carets escape one reading, so cmd.exe must read the string exactly once. It
reads a command twice in a parenthesized block on either side of a pipe
(`(<string>) | more`), in `for /f ... in ('<string>')`, and when the string is
the argument of another `cmd /c`; those are outside the guarantee. Save a batch
file in the code page cmd.exe reads it with (or as UTF-8 after `chcp 65001`):
a byte misread in another code page can swallow a caret.

### `powershell`

`& '<program>' '<arg>' ...`: the call operator and single-quoted literals, in
which PowerShell expands nothing.

PowerShell reads the program after `&` as a wildcard pattern. Windows
PowerShell 5.1 then fails to start `C:\a[]b\tool.exe` ("The specified wildcard
character pattern is not valid") and, given `C:\q[1]\tool.exe`, starts
`C:\q1\tool.exe` if that exists. PowerShell 7 reads the path literally, but
when the named file is missing it may start another file that matches. So a
program that contains `[`, `]`, `` ` ``, `*` or `?` becomes code that picks its
spelling by version: the pattern with those characters escaped by a backtick
for 5.1 (which PowerShell 7 would not unescape), `Get-Item -LiteralPath` for 7.
Exactly the named file starts, or nothing does:

```text
& $(if ($PSVersionTable.PSVersion.Major -lt 6) {'C:\q`[1`]\tool.exe'} else {Microsoft.PowerShell.Management\Get-Item -LiteralPath 'C:\q[1]\tool.exe'}) 'a'
```

Arguments are not read as patterns: `[`, `*` and `?` in them are passed as
they are.

The output is printable ASCII only. A string with any other character
(non-ASCII, tab, line feed) becomes a subexpression such as
`$('caf'+[char]0x00E9)`. Windows PowerShell 5.1 reads a script file without a
byte order mark in the ANSI code page, and there the UTF-8 bytes of a character
like `Ñ` include `‘`, which PowerShell treats as a single quote: a literal
`'Ñ;calc;#'` would end early and run `calc`. ASCII reads the same in every code
page. Use each token from `quote` as one whole argument: to pass
`--name=value`, quote the whole `--name=value`.

PowerShell then builds the program's command line from the values, and Windows
PowerShell 5.1 (also PowerShell 7 with
`$PSNativeCommandArgumentPassing = 'Legacy'`) does that differently from
PowerShell 7.3+. Only arguments that every version passes the same way are
accepted.

| Refused | Why |
| --- | --- |
| an empty argument | Windows PowerShell 5.1 drops it. |
| `"` | Windows PowerShell 5.1 passes it unescaped; the program then splits or joins arguments. |
| whitespace and a trailing `\` | Windows PowerShell 5.1 does not double the trailing backslash, so the closing quote is escaped and the next argument is joined to this one. |
| exactly `--%` | PowerShell takes it as the stop-parsing token even when it is quoted, drops it, and passes every later argument without quotes and with `%name%` expanded. |
| NUL | Ends the command line. |

With `-Command`, PowerShell exits with 1 when the program fails, not with the
program's exit code. When the code matters, for example in a hook, append
`; if ($?) { exit 0 }; if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1`
(the form Codex appends to its hooks): 0 on success, the program's own exit
code when it is not 0, and 1 when the program did not start. Do not append
only `; exit $LASTEXITCODE`: when the program did not start, `$LASTEXITCODE`
is empty and PowerShell exits with 0, so the failure looks like success.

```rust
use winquote::powershell;

const EXIT: &str = "; if ($?) { exit 0 }; if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1";

fn main() -> Result<(), winquote::Error> {
    let code = powershell::join(r"C:\Users\alice\bin\tool.exe", ["hook", "pre-commit"])?;
    let command = format!("{code}{EXIT}");
    assert_eq!(
        command,
        r"& 'C:\Users\alice\bin\tool.exe' 'hook' 'pre-commit'; if ($?) { exit 0 }; if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1"
    );
    Ok(())
}
```

## Limits of the guarantee

- **The program must read its command line with the Microsoft C runtime
  rules**, as nearly every Windows program does (C and C++ with the Microsoft
  or Universal C runtime, Rust, Go, .NET, Python). Programs with their own
  parser are outside the guarantee.
- **cmd.exe and batch files** (`.bat`, `.cmd`) are refused as the program in
  every module, also with trailing dots or spaces, alternate data streams, and
  `.` or `..` segments: cmd.exe reads their arguments with other rules (after
  `/c`, `&` in an argument starts a second command). `std::process::Command`
  handles batch files, and the `cmd` module builds lines for cmd.exe. A name
  without an extension can still resolve to a batch file through `PATHEXT`, a
  renamed copy of cmd.exe cannot be recognized, and in PowerShell a bare name
  can resolve to an alias or a function: pass the program as a full path with
  its extension.
- **Wildcards.** Programs linked with the Universal C runtime's `setargv.obj`
  expand `*` and `?` even in quoted arguments; no quoting can prevent that.
- **Code pages.** The output is Unicode text. Converting it to an ANSI code page
  with best-fit mapping (for example for `CreateProcessA`), or a program that
  reads its command line through the ANSI APIs in a legacy code page, can turn
  `＂` (U+FF02) into `"`, `＆` into `&` or, in code page 932, `¥` into `\`, and
  so move argument boundaries. PowerShell output is ASCII and immune to this on
  the PowerShell side.
- **One reader per string.** Each module's output is for its own reader. Do not
  pass the output of `cmd` to PowerShell, or the reverse; build the string for
  the reader that reads it first.
- **Length.** `cmd` refuses lines over 8,189 bytes. The others do not check:
  a command line holds 32,767 UTF-16 code units, and the PowerShell form spends
  about 15 characters on each non-ASCII character, so a `-Command` with a few
  thousand such characters will not start (it fails, it does not run anything
  else).

## How it is tested

- Unit tests for every quoting and refusal rule.
- Independent models of the three readers (the C runtime under both the old and
  new `""` rules, cmd.exe's `/c` quote stripping and its caret, quote and
  operator scan, PowerShell's tokenizer and its native-argument passing in 5.1
  Legacy, 7 Legacy and 7 Standard), checked against every known hard case and
  20,000 random cases per module on Linux and Windows.
- The real readers on GitHub's Windows runners (Windows Server 2022 and 2025):
  `CreateProcessW`; cmd.exe in six ways (`/s /c "…"`, `/c "…"`, `/c …`,
  `/s /c …`, `/v:on`, `/e:off`) and from a batch file; Windows PowerShell 5.1
  and PowerShell 7 from a script without a byte order mark and from
  `-Command`, PowerShell 7 also under each `$PSNativeCommandArgumentPassing`
  value. A small program prints the argv it received as parsed by Rust's `std`,
  `CommandLineToArgvW` and the Universal C runtime, and every case must match
  exactly, argv\[0\] included. The programs live in directories named with
  `` & ( ) ^ $ @ ' ` ; , = + # { } [ ] ~ ``, non-ASCII and the Unicode quotes
  and, where allowed, `%` and `!`, among them `[]`, an unclosed `[` and a `[1]`
  in the file name. PowerShell must also start exactly the named file when
  another file matches its path read as a wildcard pattern, start nothing when
  the named file is missing, and exit with the program's code under the
  recommended suffix. The wildcard handling was also checked once with
  PowerShell 7.0.13, 7.2.24 and 7.4.6 on the same runners.
- The same harness must fail on strings known to be read wrongly (the unescaped
  form that started this crate, what Windows PowerShell 5.1 mangles, `--%`, a
  non-ASCII literal in a script without a byte order mark, the plain program
  literal of 0.1.0 in a directory named with `[ ]`, `; exit $LASTEXITCODE`
  after a program that did not start), so that a passing run means something.

## Minimum supported Rust version

Rust 1.85.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in this crate by you, as defined in the Apache-2.0 license, shall
be dual licensed as above, without any additional terms or conditions.
