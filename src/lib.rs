//! Build Windows command lines from a program and an argument array, for the
//! reader that will parse them: a program's C runtime, cmd.exe, or PowerShell.
//!
//! On Windows a command line is one string, and each reader splits it with its
//! own rules. A path such as `C:\Users\alice&bob\tool.exe` is harmless to a C
//! runtime but runs a second command when cmd.exe reads it unquoted; `$HOME` is
//! expanded by PowerShell; `%PATH%` by cmd.exe even inside quotes. `winquote`
//! builds the string for one named reader so that the program receives exactly
//! the arguments you gave, and returns an [`Error`] when that cannot be
//! guaranteed, instead of a string that might be read differently.
//!
//! | The string is read by | Use | Output for `tool.exe` with `a b` and `x&y` |
//! | --- | --- | --- |
//! | the program itself (`CreateProcessW`; `quote` for `raw_arg`) | [`msvcrt`] | `"tool.exe" "a b" x&y` |
//! | cmd.exe (`cmd /c`, `_wsystem()`, a batch file) | [`cmd`] | `@"tool.exe" ^"a b^" x^&y` |
//! | PowerShell (`-Command`, a script) | [`powershell`] | `& 'tool.exe' 'a b' 'x&y'` |
//!
//! Each module has the same two functions:
//!
//! - `join(program, args)` builds the whole command line.
//! - `quote(arg)` quotes one argument, the piece `join` puts after the program.
//!
//! ```
//! use winquote::{cmd, msvcrt, powershell};
//!
//! let program = r"C:\Users\alice\bin\tool.exe";
//! let args = ["--message", "it's 100% done & tested"];
//!
//! assert_eq!(
//!     msvcrt::join(program, args)?,
//!     r#""C:\Users\alice\bin\tool.exe" --message "it's 100% done & tested""#,
//! );
//! assert_eq!(
//!     powershell::join(program, args)?,
//!     r"& 'C:\Users\alice\bin\tool.exe' '--message' 'it''s 100% done & tested'",
//! );
//! // cmd.exe cannot be given `%` safely, so it is refused.
//! let error = cmd::join(program, args).unwrap_err();
//! assert_eq!(error.kind(), winquote::ErrorKind::Percent);
//! assert_eq!(error.position(), Some(winquote::Position::Argument(1)));
//! # Ok::<(), winquote::Error>(())
//! ```
//!
//! # What the guarantee covers
//!
//! The program must be a native executable that reads its command line with
//! the Microsoft C runtime rules, which nearly every Windows program does
//! (C and C++ with the Microsoft or Universal C runtime, Rust, Go, .NET,
//! Python). Programs that parse the command line themselves, or read it
//! through the ANSI APIs in a legacy code page (where Windows' best-fit
//! conversion can turn `＂` into `"`), are outside the guarantee. cmd.exe
//! itself and batch files are refused as the program: cmd.exe reads their
//! arguments with other rules ([`std::process::Command`] handles batch files,
//! and [`cmd`] builds lines for cmd.exe). With cmd.exe and
//! PowerShell, pass the program as a full path with its extension, so that it
//! cannot resolve to a batch file, an alias or a function.

pub mod cmd;
mod error;
pub mod msvcrt;
pub mod powershell;
mod program;

pub use error::{Error, ErrorKind, Position};

/// Runs the examples in the README as doctests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
