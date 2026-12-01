# `powershell`: wildcard characters in the program, and the exit-code advice (0.1.1)

Date: 2026-12-01.
Status: the direction (fix both, release as 0.1.1, use the exit-code form that
Codex appends) was given by the user; this document records the form chosen
for the program and why.

## 1. What was wrong

A downstream runner built a Codex hook with
`powershell::join(exe, ["codex-hook", guard])` and ran it with
`pwsh -NoProfile -Command` and `powershell -NoProfile -Command` on GitHub's
Windows runners. With the executable in a directory named like
`` a b$%&()^@!`';,=+#{}[]~ café ユーザー ``, the program did not start
("The specified wildcard character pattern is not valid").

1. **`[ ]` in the program.** PowerShell's call operator reads the path as a
   wildcard pattern, also when it is a single-quoted literal. 0.1.0 wrote the
   program as a plain literal, and its spec (6.1) and README claimed `[ ]` and
   backtick were verified. The directory tried was `f[g]h`: a valid pattern
   that matched no other file, so Windows PowerShell 5.1 fell back to the
   literal path.
2. **Exit codes.** The README and the module docs recommended appending
   `; exit $LASTEXITCODE`. When the program does not start, `$LASTEXITCODE` is
   empty and PowerShell exits with 0: the failure looks like success.

## 2. What PowerShell does (probed on the runners)

Probes on `windows-2022` and `windows-2025` (Windows PowerShell 5.1.20348 and
5.1.26100, PowerShell 7.6.10, and PowerShell 7.0.13, 7.2.24 and 7.4.6 from the
release zips), each through `-Command` and from a script file without a byte
order mark, with a copy of `argv-echo` in directories such as `f[g]h`, `a[]b`,
`x[y`, `x]y`, `[a]`, `[]`, `[ab]c`, `` a`b ``, ``` a``b ```, `` a`[b] ``, the
downstream name above, `argv-echo[1].exe`, `[.exe` and `\\?\` paths:

| | Windows PowerShell 5.1 | PowerShell 7.0 to 7.6 |
| --- | --- | --- |
| plain literal `& '<path>'` | Reads a pattern first. A path that is not a valid pattern (`[]`, an unclosed `[`) does not start. A path that matches another file starts that file: `q[1]` started `q1` (when it exists), ``` a``b ``` started `` a`b ``. A valid pattern that matches nothing falls back to the literal path. | Reads the literal path. When no file has that path, reads it as a pattern and starts a matching file: a missing `[ab]c\x.exe` started `ac\x.exe`. |
| backtick-escaped `[ ] `` ` * ?` | Starts exactly the named file, also with a decoy named like the escaped spelling. | Never unescapes: "is not recognized" for every path with a wildcard character. |
| `& (Get-Item -LiteralPath '<path>')` | Converts the `FileInfo` back to a string and reads a pattern: same failures as the plain literal. | Starts the named file; nothing when it is missing (Get-Item fails). |
| `$ExecutionContext.InvokeCommand.GetCommand('<path>', 'Application')` | Pattern: invalid patterns throw. | Same. |
| `GetCommand` or `Get-Command -Name` with the escaped path | Works. | Fails (returns nothing). |

Arguments are never read as patterns: `'a[b]' '[x' 'y]' '*' 'q?'` reached the
program unchanged in every version. Linux's pwsh 7.6 starts the plain literal
for every one of these paths, so the behaviour can only be probed on Windows.

No single string reads the same in both: 5.1 needs the escapes, 7 rejects them.

## 3. Chosen form

A program that contains `[`, `]`, `` ` ``, `*` or `?` (the last two can only
come from the `\\?\` prefix on Windows) is written as

```text
$(if ($PSVersionTable.PSVersion.Major -lt 6) {<escaped>} else {Microsoft.PowerShell.Management\Get-Item -LiteralPath <literal>})
```

where `<escaped>` is the path with a backtick before each of those characters
and `<literal>` the path itself, each written by the usual string rule (a
single-quoted literal, or `$('…'+[char]0x…)` for non-ASCII). Any other program
stays the plain string, so the output of 0.1.0 is unchanged for it.

- 5.1 reads `<escaped>` as a pattern that matches only the named path; it never
  starts another file, and nothing when the file is missing.
- 7 gets a `FileInfo` from `-LiteralPath` and starts that file; when the file is
  missing, `Get-Item` fails and nothing starts (the probe showed the plain
  literal starting a decoy in that case).
- `$PSVersionTable.PSVersion.Major -lt 6` rather than `$PSEdition`, which does
  not exist before 5.1. PowerShell Core 6 is not supported by Microsoft and was
  not probed; it takes the `Get-Item` branch.
- `Get-Item` is module-qualified so that an alias or a function named
  `Get-Item` (for example from a profile, which hook runners may load) is not
  used.
- Every character is still printable ASCII, and the form works from
  `-Command` and from a script file in every version above.
- When the program does not start, the statement fails, so `$?` is false and
  the recommended exit suffix exits with 1.

The public API does not change. The output changes only for programs with a
wildcard character, which 0.1.0 started wrongly or not at all in 5.1, so this
ships as a patch release (0.1.1) with the change noted in the CHANGELOG.

## 4. Rejected

- **Backtick escapes alone.** PowerShell 7 never removes them, so no program
  with a wildcard character starts.
- **`Get-Item -LiteralPath` alone.** 5.1 turns the result back into a string
  and reads it as a pattern.
- **`GetCommand` / `Get-Command`.** With the literal path, invalid patterns
  throw in both versions; with the escaped path, 7 finds nothing.
- **Refusing programs with wildcard characters** (a new `ErrorKind`, allowed by
  `#[non_exhaustive]`). It would refuse real profile and install directories,
  and refusing only invalid patterns is not enough, since 5.1 starts a matching
  file for valid ones.
- **The plain literal in the PowerShell 7 branch.** It starts a matching file
  when the named one is missing.
- **Changing the current directory first** (`Set-Location -LiteralPath`). It
  changes session state and the file name itself can contain `[ ]`.

## 5. Exit codes

The docs now recommend the form that Codex appends to its hook commands,

```text
; if ($?) { exit 0 }; if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1
```

Probed in 5.1 and 7.6: a program exiting with 0, 3 and -1 gives 0, 3 and -1; a
missing program and a program that 5.1 cannot start (`a[]b` in the plain form)
give 1. `; exit $LASTEXITCODE` gives 0 for both of the latter. The crate does
not add a constant for the suffix, to keep the public API of 0.1.x unchanged.

## 6. Tests added

- `testkit/tests/windows.rs`:
  - two more programs in every round trip (a directory named
    `` a[]b x[y z] [q] w`v {}[]~ café u[ `` and `plain\argv-echo[1].exe`), and
    every PowerShell round trip now checks argv\[0\] too;
  - `powershell_starts_only_the_named_program`: `q[1]` next to `q1` and
    `` q`[1`] ``, and a missing `[ab]c` next to `ac`, in 5.1 and 7;
  - `powershell_exit_code_with_the_recommended_suffix`: exit codes 0, 3 and 4
    (the last from the wildcard directory) and 1 for a missing program;
  - `harness_detects_known_breakage`: the plain literal of 0.1.0 fails for
    `a[]b x[y` and starts `q1` for `q[1]` in 5.1, and `; exit $LASTEXITCODE`
    exits with 0 after a missing program.
- `testkit` model: `ps::invocation` reads the new program form, requires the
  5.1 spelling to be fully escaped and both spellings to name the same file,
  and rejects a plain program with a wildcard character (the 0.1.0 output
  fails the model tests for `C:\a[b]\x.exe`, `` C:\a`b\x.exe `` and the `\\?\`
  programs).
