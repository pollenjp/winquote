//! Checks on the program (argv\[0\]) shared by the three modules.

use crate::error::{Error, ErrorKind, Position};

/// Returns the first character of `s` that `rule` refuses, as an error.
pub(crate) fn first_refused(
    s: &str,
    rule: impl Fn(char) -> Option<ErrorKind>,
) -> Result<(), Error> {
    match s
        .char_indices()
        .find_map(|(i, c)| rule(c).map(|kind| Error::at_char(kind, i, c)))
    {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Checks a program name. `rule` refuses the characters that the module
/// cannot pass (it must refuse NUL); `"` is refused here.
///
/// Order: empty, then the first refused character, then cmd.exe, then batch
/// files.
pub(crate) fn check(program: &str, rule: impl Fn(char) -> Option<ErrorKind>) -> Result<(), Error> {
    let result = if program.is_empty() {
        Err(Error::new(ErrorKind::EmptyProgram))
    } else {
        first_refused(program, |c| match c {
            '"' => Some(ErrorKind::QuoteInProgram),
            _ => rule(c),
        })
        .and_then(|()| {
            if names_cmd_exe(program) {
                Err(Error::new(ErrorKind::CmdExe))
            } else if names_batch_file(program) {
                Err(Error::new(ErrorKind::BatchFile))
            } else {
                Ok(())
            }
        })
    };
    result.map_err(|error| error.at(Position::Program))
}

/// The file names `program` may refer to, for the best-effort checks below.
///
/// Windows applies `.` and `..` segments and drops trailing dots and spaces
/// before it opens a path, and the exact rules for unusual segments (`...`,
/// `.. `) are not documented. Every plausible reading is returned, so that a
/// check refuses the program if any reading names a file it refuses.
fn file_names(program: &str) -> Vec<&str> {
    let bytes = program.as_bytes();
    let path = if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        &program[2..]
    } else {
        program
    };
    let mut names = Vec::with_capacity(3);
    names.extend(path.rsplit(['\\', '/']).next());
    // Readings of segments made only of dots and spaces: only `..` goes up, or
    // anything starting with `..` goes up. Every other such segment stays put.
    for dot_dot_like in [false, true] {
        let mut stack: Vec<&str> = Vec::new();
        for segment in path.split(['\\', '/']) {
            let only_dots_and_spaces = segment.trim_end_matches(['.', ' ']).is_empty();
            if segment == ".."
                || (dot_dot_like && only_dots_and_spaces && segment.starts_with(".."))
            {
                stack.pop();
            } else if !only_dots_and_spaces {
                stack.push(segment);
            }
        }
        names.extend(stack.last().copied());
    }
    names
}

/// The pieces of a file name: the name, then alternate data streams after
/// `:`, each without trailing dots and spaces (Windows ignores them).
fn pieces(name: &str) -> impl Iterator<Item = &str> {
    name.split(':')
        .map(|piece| piece.trim_end_matches(['.', ' ']))
}

/// Best-effort check whether `program` names a batch file (`.bat` or `.cmd`,
/// including `x.bat.`, `x.bat `, `x.cmd::$DATA` and `x.bat\.`). A name resolved
/// through `PATHEXT` cannot be seen.
pub(crate) fn names_batch_file(program: &str) -> bool {
    file_names(program)
        .into_iter()
        .flat_map(pieces)
        .any(|piece| {
            let piece = piece.as_bytes();
            piece.len() >= 4 && {
                let extension = &piece[piece.len() - 4..];
                extension.eq_ignore_ascii_case(b".bat") || extension.eq_ignore_ascii_case(b".cmd")
            }
        })
}

/// Best-effort check whether `program` names cmd.exe (`cmd` or `cmd.exe` in
/// any directory and any case). A renamed copy cannot be seen.
pub(crate) fn names_cmd_exe(program: &str) -> bool {
    file_names(program).into_iter().any(|name| {
        let name = pieces(name).next().unwrap_or("");
        name.eq_ignore_ascii_case("cmd") || name.eq_ignore_ascii_case("cmd.exe")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nul_only(c: char) -> Option<ErrorKind> {
        (c == '\0').then_some(ErrorKind::Nul)
    }

    #[test]
    fn batch_files_are_detected() {
        for program in [
            "x.bat",
            "X.BAT",
            "x.bat.",
            "x.bat ",
            "x.bat. .",
            "x.cmd::$DATA",
            "x.bat:stream",
            "C:x.bat",
            r"dir\x.Cmd",
            "dir/x.cmd",
            r"\\?\C:\x.bat",
            r"C:\Users\alice\run.cmd",
            r"C:\t\run.bat\.",
            r"C:\t\run.bat\x\..",
            r"C:\t\run.bat\x\.. ",
            r"C:\t\run.bat\...",
            r"C:\t\x.exe\..\run.bat",
            ".bat",
        ] {
            assert!(names_batch_file(program), "{program:?}");
        }
    }

    #[test]
    fn other_programs_are_not_batch_files() {
        for program in [
            "x.batch",
            "x.cmd.exe",
            r"dir.bat\x.exe",
            "batch",
            "x.exe",
            "x",
            r".bat-files\x.exe",
            r"C:\t\run.bat\x.exe",
            "C:",
            "",
        ] {
            assert!(!names_batch_file(program), "{program:?}");
        }
    }

    #[test]
    fn cmd_exe_is_detected() {
        for program in [
            "cmd",
            "cmd.exe",
            "CMD.EXE",
            r"C:\Windows\System32\cmd.exe",
            r"C:\Windows\System32\cmd",
            "cmd.exe.",
            "cmd.exe::$DATA",
            r"C:\Windows\System32\cmd.exe\.",
            "C:cmd.exe",
        ] {
            assert!(names_cmd_exe(program), "{program:?}");
        }
        for program in ["cmdx.exe", "cmd.exe.exe", r"cmd\x.exe", "pwsh.exe", "xcmd"] {
            assert!(!names_cmd_exe(program), "{program:?}");
        }
    }

    #[test]
    fn check_reports_empty_quote_nul_cmd_and_batch() {
        let error = check("", nul_only).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::EmptyProgram);
        assert_eq!(error.position(), Some(Position::Program));

        let error = check("a\"b", nul_only).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::QuoteInProgram);
        assert_eq!(error.offset(), Some(1));

        let error = check("a\0b", nul_only).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Nul);
        assert_eq!(error.offset(), Some(1));

        let error = check("x.bat", nul_only).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::BatchFile);
        assert_eq!(error.offset(), None);

        let error = check(r"C:\Windows\System32\cmd.exe", nul_only).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::CmdExe);

        assert!(check(r"C:\Program Files\x.exe", nul_only).is_ok());
    }

    #[test]
    fn check_reports_the_first_refused_character() {
        let error = check("a\0\"", nul_only).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Nul);
        let error = check("a\"\0", nul_only).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::QuoteInProgram);
        // A refused character wins over a batch file name.
        let error = check("a\0.bat", nul_only).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Nul);
    }
}
