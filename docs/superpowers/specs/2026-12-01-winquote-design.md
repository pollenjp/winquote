# winquote v0.1 design

Date: 2026-12-01.
Status: the direction (approach A below) was approved by the user; this document
records the design that follows from it.

## 1. Intent

Programs often have to hand a command to something on Windows as one string: a
hook command in a JSON config, a line that a tool runs with `cmd.exe /c`, a
PowerShell `-Command`. The caller knows the program and its arguments as an
array; the reader of the string parses it back. A wrong quote is not cosmetic.
Example that started this crate: a runner registered a hook as the string
`cmd.exe /d /c "<exe>" codex-hook <guard>`, which the host passes to
PowerShell. With the executable under a user profile such as `C:\Users\a&b`,
cmd.exe stripped the quotes and ran the text after `&` as a second command
(checked on Windows; see 6.1). Profiles with `$` or `%` in the name were
expanded by PowerShell and cmd.exe instead.

`winquote` turns `(program, args)` into one string for a named reader, so that
`program` receives exactly `args`, and returns an error when it cannot promise
that.

Prior art (checked 2026-12-01): `shell-quote` 0.8 covers Bash, Zsh, fish and
sh; `shlex` and `shell-words` cover POSIX; `shell-escape` 0.1.5 (no release since
2020) covers only the MSVCRT rules on Windows. Python's `mslex` covers cmd.exe
and MSVCRT but not PowerShell. No maintained Rust crate covers cmd.exe and
PowerShell.

## 2. Goals, non-goals, anti-goals

Goals:

- From a program and an argument array, build one command-line string for each
  of three readers: the MSVC C runtime's argv rules, cmd.exe, and PowerShell
  (Windows PowerShell 5.1 and PowerShell 7).
- For cmd.exe and PowerShell, the string starts the program so that the
  program's C runtime parses exactly the given arguments: the reader's own
  parsing and the C runtime's parsing are handled together.
- Refuse, with an error, any input that cannot be passed reliably. Never return
  a string that silently changes the arguments.
- No runtime dependencies. Publishable on crates.io.
- Verified against the real readers on Windows in CI.

Non-goals for v0.1:

- Parsing (string to array). cmd.exe has no single parse; this would roughly
  double the work.
- POSIX shells (use `shell-quote` or `shlex`).
- Batch files (`.bat`, `.cmd`) as the program. They are refused;
  `std::process::Command` handles them since Rust 1.77.2.
- PowerShell code other than "run this native program with these arguments"
  (no literals for cmdlet parameters, no script blocks).
- Spawning processes.
- `OsStr` input (unpaired surrogates).
- Escapes that work only when the caller's cmd.exe settings are known (batch
  `%%`, the `%cd:~,%` trick, `^^!` for delayed expansion).

Anti-goals (would make it a failure even if it "works"):

- Returning a mostly-right string for input it cannot handle. The failure mode
  of a wrong quote is command or argument injection.
- Tricks that fail open when the environment differs from what the crate
  assumed, for example `%cd:~,%`, which needs command extensions: with them
  off, the text between two user `%` is expanded as a variable again.

## 3. Approaches

- **A, chosen by the user:** one module per reader (`msvcrt`, `cmd`,
  `powershell`), each with `quote(arg)` and `join(program, args)`. The
  combinations are fixed (cmd.exe then the C runtime, PowerShell then the C
  runtime), so the tests close over three cases.
- **B, rejected:** composable layers stacked by the caller. Each combination
  needs its own tests, and the combinations are not really stackable: cmd.exe
  does not parse its own command line with the C runtime rules, and PowerShell's
  native-argument stage depends on the PowerShell version.
- **C, rejected:** a `Command`-like builder. Same contents as A with one more
  layer to learn; it adds no safety.

## 4. Decisions made by the commander

- Crate name `winquote`; public repository; license `MIT OR Apache-2.0`
  (`LICENSE-MIT`, `LICENSE-APACHE`); no runtime dependencies (dev-dependencies
  allowed); edition 2024.
- README, rustdoc, commit messages and this spec are written in English.
- Tests: on GitHub Actions Windows runners, a small executable prints the argv
  it received; it is started through the real cmd.exe, pwsh (7) and powershell
  (5.1) with random strings (property-based) and known hard cases. Linux CI runs
  the unit tests, clippy and rustfmt.
- Using the crate in the dotfiles Codex hook is a separate PR after publishing.

## 5. Design

### 5.1 Contract shared by the three modules

```rust
pub fn quote(arg: &str) -> Result<String, Error>;
pub fn join<I>(program: &str, args: I) -> Result<String, Error>
where
    I: IntoIterator,
    I::Item: AsRef<str>;
```

- `join(program, args)`: the returned string, given to the module's reader,
  starts `program` so that its C runtime parses `args` as argv[1..] exactly.
- `quote(arg)`: one argument token for that reader, the piece `join` puts after
  the program. The program (argv[0]) follows other rules, so it is only handled
  inside `join`.
- "The C runtime parses" means the rules of the MSVC CRT since 2008 and the
  Universal CRT. The output never contains `""` inside a quoted section, the
  one place where those rules differ from the older `msvcrt.dll`, from
  `CommandLineToArgvW` and from Rust's own parser, so all of them read it the
  same way.
- Errors are refusals with a reason (5.5). Every module refuses a NUL anywhere:
  Windows command lines are NUL-terminated, so everything after it would be
  dropped silently.
- Every module refuses these programs: empty; containing `"` (argv[0] has no
  escape, and Windows file names cannot contain `"`); cmd.exe itself, which
  does not read its command line with the C runtime rules (after `/c`, `&` in
  an argument starts a second command); naming a batch file (5.6).
- The program is always quoted, as .NET and Rust's `std` do for argv[0]. This
  also stops `CreateProcess` from guessing where an unquoted path with spaces
  ends.

Assumptions that are documented but cannot be checked by a string library:

- The program is a native executable that reads its command line with the MSVC
  CRT rules (UTF-16 `wmain`, or `main` with a UTF-8 active code page). Programs
  that read it through the ANSI APIs in a legacy code page get Windows'
  best-fit conversion first (for example U+FF02 `＂` becomes `"`, and `¥`
  becomes `\` in code page 932), which can move argument boundaries.
- cmd.exe: the program resolves to an external executable. A name without an
  extension can resolve through `PATHEXT` to a batch file; pass a full path with
  the extension.
- PowerShell: the program resolves to a native executable. A bare name can
  resolve to an alias or function (Windows PowerShell 5.1 has a `curl` alias);
  a full path avoids that.
- The string reaches its reader as the Unicode text it is. A conversion to an
  ANSI code page with best-fit mapping, or a file read in a code page other
  than the one it was written in, can turn bytes or characters into quotes and
  operators. The `powershell` output is printable ASCII and so immune on the
  PowerShell side (5.4); cmd.exe has no escape for non-ASCII characters, so for
  `cmd` this stays a documented condition (5.3).

### 5.2 `msvcrt`

Reader: a program's C runtime, given the string as its command line (for
example `lpCommandLine` of `CreateProcessW`).

`join`: `"` + program + `"`, then for each argument a space and `quote(arg)`.

`quote(arg)`:

- Bare if the argument is non-empty and contains no whitespace (Unicode
  `White_Space`, a superset of the space and tab the C runtime splits on), no
  `"`, and no `*` or `?`. Quoting `*` and `?` is harmless and stops wildcard
  expansion in runtimes that skip quoted arguments (`msvcrt.dll`, used by MinGW
  programs). The Universal CRT's `setargv.obj` expands quoted arguments too, so
  wildcard expansion in the program is outside the contract.
- Otherwise `"` + body + `"`. In the body, a run of n backslashes followed by
  `"` becomes 2n+1 backslashes and `"`; a run of n backslashes at the end
  becomes 2n backslashes; other backslashes stay; `"` becomes `\"`. `""` is
  never emitted.

Refuses: NUL (and the program rules in 5.1).

### 5.3 `cmd`

Reader: cmd.exe, parsing the string as a command line, then the program's C
runtime. The string works in each of `cmd.exe /d /s /c "<S>"`,
`cmd.exe /d /c "<S>"`, `cmd.exe /d /c <S>`, `cmd.exe /d /s /c <S>`, after
`&&` and inside a parenthesized block, and as a line in a batch file (all
tested). Typing it at an interactive prompt is not promised: a tab inside an
argument starts file-name completion there.

cmd.exe must read the string exactly once: carets escape one reading. A
parenthesized block on either side of a pipe (handed to a new cmd.exe), the
command of `for /f ... in ('<S>')`, and `<S>` as the argument of another
`cmd /c` are read twice and are outside the contract. A batch file must be in
the code page cmd.exe reads it with (or UTF-8 after `chcp 65001`): a UTF-8 byte
read as a lead byte of code page 932 swallows the next byte, which can be a
caret.

`join`: `@"` + program + `"`, then for each argument a space and `quote(arg)`.

- The leading `@` (normally "do not echo this command") is removed by cmd.exe
  and not passed to the program. It keeps the string from starting with `"`.
  cmd.exe's `/c` handling strips "the first and the last quote of the line"
  when the line starts with a quote and the old rules apply; with an unquoted
  `/c <S>`, that removes the quote that protects the program path and the last
  quote of the arguments. That is the original bug. With `@` first, the four
  `/c` forms above all leave `S` intact.
- The program sits in real cmd.exe quotes. Inside them `& | < > ( ) ^` are
  literal. A quoted command name is looked up only as an external program, so
  a program named `echo` or `dir` never runs the cmd.exe built-in.

`quote(arg)`: take the C runtime token `t = msvcrt::quote(arg)`, then put `^`
before every `^ & | < > ( ) "` in `t`.

- Because every `"` becomes `^"`, cmd.exe never opens a quoted section in the
  argument part. Every special character is therefore outside quotes, where
  `^` escapes it. cmd.exe removes the carets and passes `t` unchanged to the
  program, which parses `t` back to the argument.
- `, ; =` and runs of spaces are passed through unchanged (verified), so they
  need no escape.

Refuses, in the program and in arguments:

- `%`: cmd.exe expands `%name%` before anything else, inside quotes too. No
  escape works everywhere: `^%` does not work inside quotes and still expands
  if a variable whose name ends in `^` exists; `%%` works only in batch files;
  `%cd:~,%` needs command extensions and fails open without them.
- `!`: expanded as `!name!` when delayed expansion is on (`/v:on`, or the
  `DelayedExpansion` registry value), which the string cannot see. The escape
  needed when it is on (`^^!`) leaves a stray `^` when it is off.
- C0 control characters other than tab (U+0001 to U+0008, U+000A to U+001F):
  a line feed ends the command (in a batch file, the rest runs as the next
  command); a carriage return is removed; Ctrl-Z (U+001A) ends the line in a
  batch file (verified: the rest ran as a command).

Also refused: a line from `join`, or a token from `quote`, longer than 8,189
bytes of UTF-8 (`TooLong`; added after the final review). cmd.exe takes at
most 8,191 characters per command line; two are kept for the quotes of
`/s /c "<S>"`. It refuses longer `/c` lines, and a longer line in a batch file
may be split, with the rest run as a command. UTF-8 bytes are never fewer than
UTF-16 code units or the bytes of any code page a batch file may be saved in,
so the bound holds for every reading. `join` reports the input that crossed
the limit.

### 5.4 `powershell`

Reader: PowerShell (Windows PowerShell 5.1 or PowerShell 7) parsing the string
as code (a `-Command` argument, a line in a script), then PowerShell's
native-argument passing, then the program's C runtime.

`join`: `& ` + string(program), then for each argument a space and
`quote(arg)`.

Corrected in 0.1.1: PowerShell reads the program after `&` as a wildcard
pattern, so a program that contains `[`, `]`, `` ` ``, `*` or `?` is written as
`$(if ($PSVersionTable.PSVersion.Major -lt 6) {<escaped>} else
{Microsoft.PowerShell.Management\Get-Item -LiteralPath <literal>})`. The reasons
and the rejected forms are in `2026-12-01-powershell-wildcard-program-design.md`.

- `&` is the call operator. Without it, a statement starting with a quoted
  string is an expression, so `"C:\x.exe" a` is a parser error.

string(s) is printable ASCII only (U+0020 to U+007E):

- If every character of s is printable ASCII: `'` + s with `'` doubled + `'`.
  Nothing is expanded inside single quotes (`$`, backtick, `%`).
- Otherwise a subexpression `$(…)` concatenating such literals (runs of
  printable ASCII) and `[char]0xXXXX` (one per UTF-16 code unit of every other
  character), always starting with a literal (`''` if needed), because
  `[char] + [char]` adds numbers in PowerShell: `café` becomes
  `$('caf'+[char]0x00E9)`, an emoji `$(''+[char]0xD83D+[char]0xDE00)`. A
  subexpression rather than parentheses: text glued in front stays one
  argument (`--x=$(…)`), while `--x=(…)` is two (checked with pwsh). The
  tokens are still meant to be used as whole arguments (documented).

Why ASCII: PowerShell treats `‘ ’ ‚ ‛` (U+2018 to U+201B) as single quotes.
Windows PowerShell 5.1 reads a script without a byte order mark in the ANSI
code page, where UTF-8 bytes such as 0x91 (in `Ñ`, C3 91) are `‘`, so a
literal `'Ñ;calc;#'` ends early and runs `calc` (found by the builder check,
confirmed on the runner). Doubling the five quote characters, as PowerShell's
`CodeGeneration.EscapeSingleQuotedStringContent` does, protects only text that
arrives unchanged; ASCII arrives unchanged in every code page and through
line-ending conversion.

`quote(arg)`: string(arg), after the checks below.

PowerShell builds the program's command line from the argument values, and that
stage differs by version. Windows PowerShell 5.1, and PowerShell 7 with
`$PSNativeCommandArgumentPassing = 'Legacy'`, wrap a value that contains
whitespace in `"…"` without escaping, drop empty values, and pass `"` through
raw. PowerShell 7.3 and later in `Standard` or `Windows` mode (`Windows` is the
default on Windows; it uses the legacy rules only for cmd.exe, batch files and
script hosts) escape correctly. `quote` accepts only values that every mode
passes the same way, and refuses:

- an empty argument (dropped by 5.1 and Legacy);
- an argument containing `"` (passed raw by 5.1 and Legacy; the C runtime then
  removes it or joins arguments);
- an argument that contains whitespace and ends with `\` (5.1 adds the quotes
  but does not double the trailing backslashes, so the closing quote is escaped
  and the next argument is joined to this one). Whitespace here is .NET's
  `char.IsWhiteSpace`: Unicode `White_Space` (no-break space and ideographic
  space included; verified), plus U+180E, a space separator before Unicode 6.3
  that older .NET Framework data may still treat as one;
- an argument equal to `--%`. PowerShell compares each argument value with the
  stop-parsing token `--%` even when it was quoted, drops it, and passes every
  later argument raw, without quotes and with `%name%` expanded (verified in 5.1
  and 7.6, in every mode). Values that only contain `--%` are not affected.
- NUL.

Not chosen: forcing Legacy mode with `$PSNativeCommandArgumentPassing =
'Legacy'` and pre-quoting every value for the C runtime would accept every
argument, but it changes session state, breaks when the program is a cmdlet,
function or script, and depends on the legacy quirks staying as they are.

Exit codes are outside the quoting: with `-Command`, PowerShell exits with 1 when
the last command failed, not with the program's code. The README shows
appending `; if ($?) { exit 0 }; if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1`
(corrected in 0.1.1; 0.1.0 showed `; exit $LASTEXITCODE`, which exits with 0
when the program did not start, because `$LASTEXITCODE` is then empty).

### 5.5 Errors

```rust
pub struct Error { /* kind, position, offset, character */ }

impl Error {
    pub fn kind(&self) -> ErrorKind;
    pub fn position(&self) -> Option<Position>; // None from quote()
    pub fn offset(&self) -> Option<usize>;      // byte offset in the refused string
    pub fn character(&self) -> Option<char>;    // the refused character, if any
}

#[non_exhaustive]
pub enum ErrorKind {
    Nul, EmptyProgram, QuoteInProgram, BatchFile, CmdExe,  // all modules
    Percent, Exclamation, ControlCharacter, TooLong,       // cmd
    EmptyArgument, QuoteInArgument, TrailingBackslash, StopParsingToken, // powershell
}

#[non_exhaustive]
pub enum Position { Program, Argument(usize) } // index into args, from 0
```

`Error` implements `Display` (position, reason, character and offset) and
`std::error::Error`. `ErrorKind` implements `Display` (the reason alone). The
first refused character in the first refused string is reported.

### 5.6 Batch-file and cmd.exe detection

Best effort, in all three modules. Strip a leading drive designator (`C:`).
Windows applies `.` and `..` segments before it opens a path, and does not
document how it reads segments made only of dots and spaces, so take every
plausible last component: the last one as written, and the last one after
applying the segments where only `..` goes up or where anything starting with
`..` goes up (other dot-and-space segments are dropped). For each, split on `:`
(alternate data streams) and trim trailing dots and spaces from each piece
(Windows ignores them). Refuse a batch file if any piece ends with `.bat` or
`.cmd`, and cmd.exe if a name (the piece before any `:`) is `cmd` or
`cmd.exe`, ignoring ASCII case. Resolution through `PATHEXT` and a renamed copy
of cmd.exe cannot be seen and are documented.

### 5.7 Layout

```text
Cargo.toml            workspace (members: ".", "testkit") and the winquote package
src/lib.rs            crate docs, module declarations, re-exports
src/error.rs          Error, ErrorKind, Position
src/msvcrt.rs         C runtime rules (also used by cmd)
src/cmd.rs
src/powershell.rs
src/program.rs        program checks shared by the modules, batch and cmd.exe detection
testkit/              publish = false: reader models, refusal oracle, seeded generator,
                      hard cases, argv-echo, model tests (every platform) and
                      the Windows round-trip tests
docs/superpowers/     this spec and the implementation plan
.github/workflows/ci.yml
```

## 6. Verification

### 6.1 Probe (done)

Two runs on GitHub's `windows-latest` (Windows Server 2025, cmd.exe 10.0.26100,
Windows PowerShell 5.1.26100, PowerShell 7.6.x) passed hand-written strings to a
program that prints its command line and its argv as parsed by Rust's `std`,
`CommandLineToArgvW` and the Universal CRT. Findings used above:

- `@"<exe>"` survives `/c S`, `/c "S"`, `/s /c S` and `/s /c "S"`; without `@`,
  `/c S` with `&` in the path ran the text after `&` as a command.
- Caret-escaped C runtime tokens arrive unchanged, also with `/v:on`, with
  `/e:off`, in a batch file and inside parenthesized blocks. `, ; =` at the
  start of the arguments and runs of spaces are passed through.
- `%` expands inside quotes; `!` expands with `/v:on`; Ctrl-Z ends a batch line
  and the rest runs as a command.
- Quoted built-in names (`"ver"`, `"vol"`, `"cd"`) are "not recognized".
- PowerShell 5.1: the trailing backslash of `'a b\'` is not doubled; `''` is
  dropped; `'a"b'` arrives as `ab`. PowerShell 7.6 Legacy behaves like 5.1;
  Standard and Windows pass all three correctly.
- An argument equal to `--%` is swallowed in 5.1 and 7.6, and later arguments
  lose their quotes. `--%x`, `-%`, ` --%`, `--% ` and Unicode dashes are passed
  normally.
- The five single-quote characters, `[ ]`, `%`, `!`, `$`, backtick and spaces in
  the program path, tab and line feed in arguments: correct in 5.1 and 7.6.
  (Wrong for `[ ]` and backtick, found after 0.1.0: the directory tried was
  `f[g]h`, a valid pattern that matched no other file, so 5.1 fell back to the
  literal path. `a[]b` fails and `q[1]` starts `q1`; see
  `2026-12-01-powershell-wildcard-program-design.md`.)

### 6.2 Tests

- Unit tests in each module: golden strings and every refusal rule.
- Reader models (`testkit/tests/models.rs`, run on Linux and Windows):
  independent implementations of the C runtime parser (post-2008 and pre-2008
  `""` rules), of cmd.exe's `/c` quote rules plus the caret, quote and operator
  scan, and of PowerShell's tokenizer for the output form (printable ASCII,
  literals and `[char]` concatenations) plus native-argument passing for 5.1
  Legacy, 7 Legacy and 7 Standard. Property: for seeded random programs and
  arguments, `join` succeeds exactly when no refusal rule applies (an
  independent oracle), and every model then reads back the arguments.
- Windows round trips (`testkit/tests/windows.rs`, CI only): known hard cases,
  200 arguments, a long argument (for cmd also a line of 8,100 bytes) and
  seeded random cases through `CreateProcessW` (msvcrt); cmd.exe in the four
  `/c` forms, with `/v:on`, with `/e:off`, after `&&`, inside `if … ( )`, and
  from a batch file (cmd); powershell.exe and pwsh.exe from a script file
  without a byte order mark and from `-Command`, pwsh also under Legacy,
  Standard and Windows (powershell). The programs are copies of argv-echo in
  directories whose names contain special and non-ASCII characters. Each case
  checks the argv seen by Rust's `std`, `CommandLineToArgvW` and the Universal
  CRT; a run fails on any other output, on stderr, and on a second report.
- The program checks against Windows itself: every hard and constructed program
  path (prefixes × names × `.`/`..`/dot/space/stream suffixes) that
  `GetFullPathNameW` normalizes to a batch file or cmd.exe must be refused by
  every module.
- The harness must also fail on strings known to be read wrongly: the original
  form without `@`, a trailing backslash that is not doubled, what Windows
  PowerShell 5.1 mangles, `--%`, and a non-ASCII literal in a script without a
  byte order mark under 5.1.

### 6.3 CI

- Linux: `cargo fmt --check`, `cargo clippy -D warnings`, tests, `cargo doc`
  with warnings denied, the MSRV (1.85) test, `cargo package` and
  `cargo publish --dry-run`.
- Windows: tests including the round trips.

## 7. Calls made by the builder

These were not decided by the user or the commander; they are recorded here so
they can be checked.

- Outputs are `String`, not `Cow<str>`: simpler and uniform; the saving is
  negligible next to spawning a process.
- Inputs are `&str` only (no `OsStr`).
- cmd: the leading `@`, so the output survives every `/c` form.
- The program is always quoted, in every module.
- PowerShell: every argument is single-quoted, never bare. Bare words have too
  many special cases (`--%`, `@`, `,`, leading `-`, `$`, `(`), and readability
  matters less than certainty.
- msvcrt: quote `*` and `?`.
- Refuse batch-file programs and cmd.exe itself in every module (best effort,
  5.6).
- Neither the `%cd:~,%` trick nor forced Legacy mode (2, 5.4).
- PowerShell: the output is printable ASCII, with `[char]` casts in a
  subexpression for every other character (5.4). Control characters other than
  NUL are accepted and written as casts.
- cmd: lines and tokens over 8,189 UTF-8 bytes are refused (5.3).
- MSRV 1.85, the first release with edition 2024.
- A small seeded generator instead of `proptest`: no dev-dependencies, and the
  Windows round trips must batch many cases into one shell process, which does
  not fit a per-case runner. Failing cases print the seed and the inputs.
- `Cargo.lock` is committed (CI reproducibility); `testkit` is a workspace
  member with `publish = false`, so the published crate has no test-only files
  (`include` in `Cargo.toml`).
- Version 0.1.0. The LICENSE-MIT copyright line named "winquote contributors"
  instead of a person; the user later chose pollenjp (section 12).

## 8. Safety limits (also in the README)

- The program must read its command line with the MSVC CRT rules. cmd.exe and
  batch files are refused, but a name resolved through `PATHEXT`, a renamed
  copy of cmd.exe, a script host (`.vbs`, `.js`), or a program with its own
  parser (for example one that treats `/` options specially) is outside the
  contract.
- Wildcard expansion by the program (the Universal CRT's `setargv.obj`
  expands quoted arguments too).
- Code pages: best-fit conversion to an ANSI code page, ANSI programs in legacy
  code pages, and batch files saved in another code page than cmd.exe reads
  (5.1, 5.3).
- cmd.exe reading the string twice: a parenthesized block on either side of a
  pipe, `for /f ('…')`, `cmd /c` nested in another command (5.3).
- cmd.exe: `%` and `!` cannot be passed at all. Use the `powershell` or
  `msvcrt` module when they matter (8.3 short names can contain `%` and `!`
  too, so they are no way around it).
- PowerShell: empty arguments, `"`, whitespace with a trailing backslash, and
  `--%` cannot be passed in a way that every PowerShell version agrees on.
- Length: `cmd` refuses lines over 8,189 bytes; the others leave the 32,767
  UTF-16 code units of a command line to the caller. The PowerShell form spends
  about 15 characters per non-ASCII character, so a `-Command` with a few
  thousand of them fails to start (safely).
- Exit codes through `-Command` need
  `; if ($?) { exit 0 }; if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1`.

## 9. Left to the builder

Names of private helpers, the exact random alphabet and case counts, test file
organization, and the wording of error messages, within the rules above.

## 10. Builder check

A fresh reviewer read the first version of this spec as a builder would. Under
the user's rule (one approval, then straight to the PR), the builder settled
everything it raised; nothing changed the approved approach.

- Is text converted before the reader parses it (a script file without a byte
  order mark in Windows PowerShell 5.1, a batch file in another code page, ANSI
  APIs)? For PowerShell this is in scope: the output became printable ASCII
  (5.4), and a test shows the misreading on the runner. cmd.exe has no escape
  for non-ASCII characters, so for `cmd` it is a documented condition (5.1,
  5.3, 8).
- Are programs that expand wildcards in the contract? No: the Universal CRT
  expands quoted arguments too. The docs no longer claim that quoting stops it
  (5.2, 8).
- cmd.exe reading a command twice (pipes with blocks, `for /f`, nested `cmd /c`)
  consumes the carets twice: outside the contract, documented (5.3, 8).
- `C:\t\run.bat\.` and `C:\t\run.bat\x\..` passed the first batch check, and
  cmd.exe itself passed as a program: both are refused now (5.1, 5.6).
- U+180E: already part of the whitespace set for the trailing-backslash rule
  (5.4).

## 11. Final review

A fresh reviewer read the whole branch. It found no input for which a module
returns a string that the documented readers read as different arguments, and
checked the PowerShell output with a real pwsh (parse and evaluation stage).
What it raised, and what was done:

- A batch line longer than cmd.exe's limit may be split and the rest run:
  `cmd` refuses lines and tokens over 8,189 bytes (5.3).
- `--opt=` glued to a non-ASCII PowerShell token became two arguments: the
  concatenation is now a subexpression `$(…)`, and the docs say to quote whole
  arguments (5.4).
- The docs promised the `&&`, block and prompt forms of cmd.exe without tests:
  the first two are in the Windows round trips now; the prompt is no longer
  promised (a tab starts completion there) (5.3, 6.2).
- "Use an 8.3 short path" does not avoid `%` or `!`: removed (8).
- `CommandExt::raw_arg` takes `quote`, not `join` (Rust writes the program
  itself), and the ANSI `system()` needs a correct ANSI conversion: the docs say
  so and point to `_wsystem` (README, module docs).
- The harness ignored stray output and stderr and could overwrite duplicate
  reports, and the batch check's oracle restated the crate's own reading: the
  harness now fails on all three, and a Windows test checks the program checks
  against `GetFullPathNameW` (6.2).
- The PowerShell form's growth with non-ASCII text is documented (8).
- CI jobs got time limits; the crate category `os::windows-apis` (meant for
  API bindings) was dropped.

## 12. Release (after the merge)

The user decided, through the commander, on 2026-12-01:

- 0.1.0 is dated 2026-12-01, tagged `v0.1.0`, and gets a GitHub release.
- The LICENSE-MIT copyright holder is pollenjp, replacing the builder's call
  in section 7.
- Releases use crates.io Trusted Publishing. The first one, 0.1.0, is
  published by hand, because Trusted Publishing can be set up only for a crate
  that already exists.

Calls made by the builder (the steps are in `docs/releasing.md`):

- `.github/workflows/release.yml` runs on `v*` tags. The publishing job runs
  in the GitHub environment `release`, which the crates.io settings name, so
  that the environment's rules (for example, tags matching `v*` only) also
  guard publishing.
- The workflow fails unless the tag is on `main`, equals `v` followed by
  `version` in `Cargo.toml`, and has a dated section in `CHANGELOG.md`.
- It skips `cargo publish` when the crates.io sparse index already lists the
  version, so pushing `v0.1.0` after the manual publish only creates the
  GitHub release, and a re-run after a partial failure is safe.
- The GitHub release is created by the workflow, in a second job that alone
  has `contents: write` (the publishing job has `id-token: write` only), with
  the version's `CHANGELOG.md` section as the notes; it is skipped when the
  release exists.
- The release steps are in `docs/releasing.md` rather than the README, which
  is the crate's page on crates.io and is meant for users.
