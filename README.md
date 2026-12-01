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
| the program itself: `CreateProcessW`, `CommandExt::raw_arg`, a tool that passes the string to `CreateProcess` unchanged | `msvcrt` | `"tool.exe" "a b" x&y` |
| cmd.exe: `cmd.exe /c <string>`, `system()`, a line in a batch file | `cmd` | `@"tool.exe" ^"a b^" x^&y` |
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
same way. Arguments with whitespace, `"`, `*` or `?` are quoted (`*` and `?` so
that programs which expand wildcards leave them alone).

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

If you need `%` or `!`, use `powershell` or `msvcrt`, or a short (8.3) path for
the program.

### `powershell`

`& '<program>' '<arg>' ...`: the call operator and single-quoted literals, in
which PowerShell expands nothing. The five characters PowerShell reads as a
single quote (`'`, U+2018 to U+201B) are doubled. PowerShell then builds the
program's command line from the values, and Windows PowerShell 5.1 (also
PowerShell 7 with `$PSNativeCommandArgumentPassing = 'Legacy'`) does that
differently from PowerShell 7.3+. Only arguments that every version passes the
same way are accepted.

| Refused | Why |
| --- | --- |
| an empty argument | Windows PowerShell 5.1 drops it. |
| `"` | Windows PowerShell 5.1 passes it unescaped; the program then splits or joins arguments. |
| whitespace and a trailing `\` | Windows PowerShell 5.1 does not double the trailing backslash, so the closing quote is escaped and the next argument is joined to this one. |
| exactly `--%` | PowerShell takes it as the stop-parsing token even when it is quoted, drops it, and passes every later argument without quotes and with `%name%` expanded. |
| NUL | Ends the command line. |

With `-Command`, PowerShell exits with 1 when the program fails, not with the
program's exit code. Append `; exit $LASTEXITCODE` when the code matters, for
example in a hook:

```rust
use winquote::powershell;

fn main() -> Result<(), winquote::Error> {
    let code = powershell::join(r"C:\Users\alice\bin\tool.exe", ["hook", "pre-commit"])?;
    let command = format!("{code}; exit $LASTEXITCODE");
    assert_eq!(command, r"& 'C:\Users\alice\bin\tool.exe' 'hook' 'pre-commit'; exit $LASTEXITCODE");
    Ok(())
}
```

## Limits of the guarantee

- **The program must read its command line with the Microsoft C runtime
  rules**, as nearly every Windows program does (C and C++ with the Microsoft
  or Universal C runtime, Rust, Go, .NET, Python). Programs with their own
  parser are outside the guarantee.
- **Batch files** (`.bat`, `.cmd`) are refused in every module, also with
  trailing dots or spaces and alternate data streams; cmd.exe reads their
  arguments with other rules. `std::process::Command` handles batch files. A
  name without an extension can still resolve to a batch file through
  `PATHEXT`, and to an alias or a function in PowerShell: pass the program as a
  full path with its extension.
- **ANSI programs in a legacy code page** see the command line after Windows'
  best-fit conversion, which can turn `＂` (U+FF02) into `"` or, in code page
  932, `¥` into `\`, and so move argument boundaries.
- **One reader per string.** Each module's output is for its own reader. Do not
  pass the output of `cmd` to PowerShell, or the reverse; build the string for
  the reader that reads it first.
- **Length** is not checked: 32,767 UTF-16 code units for a command line, and
  8,191 characters for cmd.exe.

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
  and PowerShell 7 from a script and from `-Command`, PowerShell 7 also under
  each `$PSNativeCommandArgumentPassing` value. A small program prints the argv
  it received as parsed by Rust's `std`, `CommandLineToArgvW` and the Universal
  C runtime, and every case must match exactly. The programs live in
  directories named with `` & ( ) ^ $ @ ' ` ; , = + # { } [ ] ~ ``, the Unicode
  quotes and, where allowed, `%` and `!`.

## Minimum supported Rust version

Rust 1.85.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in this crate by you, as defined in the Apache-2.0 license, shall
be dual licensed as above, without any additional terms or conditions.
