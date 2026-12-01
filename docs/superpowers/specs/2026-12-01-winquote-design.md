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
  escape, and Windows file names cannot contain `"`); naming a batch file
  (5.6).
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

### 5.2 `msvcrt`

Reader: a program's C runtime, given the string as its command line (for
example `lpCommandLine` of `CreateProcessW`).

`join`: `"` + program + `"`, then for each argument a space and `quote(arg)`.

`quote(arg)`:

- Bare if the argument is non-empty and contains no whitespace (Unicode
  `White_Space`, a superset of the space and tab the C runtime splits on), no
  `"`, and no `*` or `?`. Quoting `*` and `?` keeps wildcard expansion off in
  programs linked with `setargv.obj` and in MinGW programs that glob; it is
  harmless elsewhere.
- Otherwise `"` + body + `"`. In the body, a run of n backslashes followed by
  `"` becomes 2n+1 backslashes and `"`; a run of n backslashes at the end
  becomes 2n backslashes; other backslashes stay; `"` becomes `\"`. `""` is
  never emitted.

Refuses: NUL (and the program rules in 5.1).

### 5.3 `cmd`

Reader: cmd.exe, parsing the string as a command line, then the program's C
runtime. The string works in each of `cmd.exe /d /s /c "<S>"`,
`cmd.exe /d /c "<S>"`, `cmd.exe /d /c <S>`, `cmd.exe /d /s /c <S>`, at an
interactive prompt, after `&&` and inside a parenthesized block, and as a line
in a batch file (for a batch file, the file's encoding must match cmd's code
page).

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

### 5.4 `powershell`

Reader: PowerShell (Windows PowerShell 5.1 or PowerShell 7) parsing the string
as code (a `-Command` argument, a line in a script), then PowerShell's
native-argument passing, then the program's C runtime.

`join`: `& ` + literal(program), then for each argument a space and
`quote(arg)`.

- `&` is the call operator. Without it, a statement starting with a quoted
  string is an expression, so `"C:\x.exe" a` is a parser error.

literal(s): `'` + s with each of `'`, `‘`, `’`, `‚`, `‛` (U+0027, U+2018 to
U+201B) doubled + `'`. PowerShell treats all five as single quotes, and doubling
any of them yields that one character. This matches PowerShell's own
`CodeGeneration.EscapeSingleQuotedStringContent`. Nothing is expanded inside
single quotes (`$`, backtick, `%`).

`quote(arg)`: literal(arg), after the checks below.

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
  `char.IsWhiteSpace`, which equals Unicode `White_Space` (no-break space and
  ideographic space included; verified);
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
appending `; exit $LASTEXITCODE` (verified to pass the code through in 5.1 and
7.6).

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
    Nul, EmptyProgram, QuoteInProgram, BatchFile,          // all modules
    Percent, Exclamation, ControlCharacter,                // cmd
    EmptyArgument, QuoteInArgument, TrailingBackslash, StopParsingToken, // powershell
}

#[non_exhaustive]
pub enum Position { Program, Argument(usize) } // index into args, from 0
```

`Error` implements `Display` (position, reason, character and offset) and
`std::error::Error`. `ErrorKind` implements `Display` (the reason alone). The
first refused character in the first refused string is reported.

### 5.6 Batch-file detection

Best effort, in all three modules: strip a leading drive designator (`C:`), take
the last path component (after the last `\` or `/`), split it on `:` (alternate
data streams), trim trailing dots and spaces from each piece (Windows ignores
them in file names), and refuse if any piece ends with `.bat` or `.cmd`, ignoring
ASCII case. Resolution through `PATHEXT` cannot be seen and is documented.

### 5.7 Layout

```text
Cargo.toml            workspace (members: ".", "testkit") and the winquote package
src/lib.rs            crate docs, module declarations, re-exports
src/error.rs          Error, ErrorKind, Position
src/msvcrt.rs         C runtime rules (also used by cmd)
src/cmd.rs
src/powershell.rs
src/program.rs        program checks shared by the modules, batch detection
tests/                cross-platform tests: golden strings, reader models, random round trips
testkit/              publish = false: argv-echo and the Windows round-trip tests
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

### 6.2 Tests

- Unit tests in each module: golden strings and every refusal rule.
- Reader models (`tests/`, run on Linux and Windows): independent
  implementations of the C runtime parser (post-2008 and pre-2008 `""` rules),
  of cmd.exe's `/c` quote rules plus the caret, quote and operator scan, and of
  PowerShell's single-quote tokenizer plus native-argument passing for 5.1
  Legacy, 7 Legacy and 7 Standard. Property: for seeded random programs and
  arguments, `join` succeeds exactly when no refusal rule applies, and every
  model then reads back the arguments.
- Windows round trips (`testkit/`, CI only): known hard cases and seeded random
  cases through `CreateProcessW` (msvcrt); cmd.exe in the four `/c` forms, with
  `/v:on`, with `/e:off`, and from a batch file (cmd); powershell.exe and
  pwsh.exe from a script file and from `-Command`, pwsh also under Legacy,
  Standard and Windows (powershell). The programs are copies of argv-echo in
  directories whose names contain special characters. Each case checks the argv
  seen by Rust's `std`, `CommandLineToArgvW` and the Universal CRT.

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
- Refuse batch-file programs in every module (best effort, 5.6).
- Neither the `%cd:~,%` trick nor forced Legacy mode (2, 5.4).
- PowerShell: control characters other than NUL are accepted (single-quoted
  strings may span lines; the native stage quotes them). The random round trips
  include them; if a reader disagrees, they become a refusal.
- MSRV 1.85, the first release with edition 2024.
- A small seeded generator instead of `proptest`: no dev-dependencies, and the
  Windows round trips must batch many cases into one shell process, which does
  not fit a per-case runner. Failing cases print the seed and the inputs.
- `Cargo.lock` is committed (CI reproducibility); `testkit` is a workspace
  member with `publish = false`, so the published crate has no test-only files
  (`include` in `Cargo.toml`).
- Version 0.1.0. The LICENSE-MIT copyright line names "winquote contributors"
  instead of a person.

## 8. Safety limits (also in the README)

- The program must read its command line with the MSVC CRT rules. Batch files
  are refused, but a name resolved through `PATHEXT`, a script host
  (`.vbs`, `.js`), a cmd.exe built-in reached without the module, or a program
  with its own parser (for example one that treats `/` options specially) is
  outside the contract.
- ANSI programs in legacy code pages: best-fit conversion (5.1).
- cmd.exe: `%` and `!` cannot be passed at all. Use the `powershell` or
  `msvcrt` module, or 8.3 short paths for programs, when they matter.
- PowerShell: empty arguments, `"`, whitespace with a trailing backslash, and
  `--%` cannot be passed in a way that every PowerShell version agrees on.
- Length limits are not checked: 32,767 UTF-16 code units for a command line,
  8,191 for cmd.exe.
- Exit codes through `-Command` need `; exit $LASTEXITCODE`.

## 9. Left to the builder

Names of private helpers, the exact random alphabet and case counts, test file
organization, and the wording of error messages, within the rules above.
