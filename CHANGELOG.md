# Changelog

All notable changes to this crate are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the crate follows
[Semantic Versioning](https://semver.org/).

## [0.1.1] - 2026-12-01

### Fixed

- `powershell::join` with a program path that contains `[`, `]`, `` ` ``, `*`
  or `?`. PowerShell reads the program after `&` as a wildcard pattern:
  Windows PowerShell 5.1 did not start a path such as `C:\a[]b\tool.exe` and
  started `C:\q1\tool.exe` when given `C:\q[1]\tool.exe`, and PowerShell 7
  could start another matching file when the named one was missing. Such a
  program is now written as code that picks its spelling by version, and
  exactly the named file starts, or nothing does. The output changes only for
  these programs, which 0.1.0 did not start correctly, so this is a patch
  release; other output is unchanged. The 0.1.0 docs wrongly said that `[ ]`
  in the program path was verified.
- The recommended way to pass the exit code through `-Command`: append
  `; if ($?) { exit 0 }; if ($LASTEXITCODE) { exit $LASTEXITCODE }; exit 1`
  instead of `; exit $LASTEXITCODE`, which exits with 0 when the program did
  not start.

## [0.1.0] - 2026-12-01

### Added

- `msvcrt`, `cmd` and `powershell` modules, each with `quote(arg)` and
  `join(program, args)`.
- `Error`, `ErrorKind` and `Position` describing refused inputs.
