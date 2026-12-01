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
/// Order: empty, then the first refused character, then batch files.
pub(crate) fn check(program: &str, rule: impl Fn(char) -> Option<ErrorKind>) -> Result<(), Error> {
    let result = if program.is_empty() {
        Err(Error::new(ErrorKind::EmptyProgram))
    } else {
        first_refused(program, |c| match c {
            '"' => Some(ErrorKind::QuoteInProgram),
            _ => rule(c),
        })
        .and_then(|()| {
            if names_batch_file(program) {
                Err(Error::new(ErrorKind::BatchFile))
            } else {
                Ok(())
            }
        })
    };
    result.map_err(|error| error.at(Position::Program))
}

/// Best-effort check whether `program` names a batch file.
///
/// Windows ignores trailing dots and spaces in file names, and a name can carry
/// an alternate data stream after `:`, so `x.bat.`, `x.bat ` and
/// `x.cmd::$DATA` all count. A name resolved through `PATHEXT` cannot be seen.
pub(crate) fn names_batch_file(program: &str) -> bool {
    let bytes = program.as_bytes();
    let rest = if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        &program[2..]
    } else {
        program
    };
    let name = rest.rsplit(['\\', '/']).next().unwrap_or(rest);
    name.split(':').any(|piece| {
        let piece = piece.trim_end_matches(['.', ' ']).as_bytes();
        piece.len() >= 4 && {
            let extension = &piece[piece.len() - 4..];
            extension.eq_ignore_ascii_case(b".bat") || extension.eq_ignore_ascii_case(b".cmd")
        }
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
            "C:",
            "",
        ] {
            assert!(!names_batch_file(program), "{program:?}");
        }
    }

    #[test]
    fn check_reports_empty_quote_nul_and_batch() {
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
