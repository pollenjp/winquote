//! The error type shared by the three modules.

use core::fmt;

/// Why a string was refused.
///
/// Every variant is a case where the crate cannot promise that the program
/// receives exactly the given arguments, so it returns an error instead of a
/// string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// A NUL character (U+0000). Windows command lines end at the first NUL,
    /// so everything after it would be lost.
    Nul,
    /// The program is empty.
    EmptyProgram,
    /// The program contains `"`. The program name (argv\[0\]) has no escape
    /// for it, and Windows file names cannot contain it.
    QuoteInProgram,
    /// The program names a batch file (`.bat` or `.cmd`). Windows runs batch
    /// files through cmd.exe, which reads their arguments with other rules.
    /// [`std::process::Command`] handles batch files.
    BatchFile,
    /// The program is cmd.exe itself. cmd.exe does not split its command line
    /// with the C runtime rules: after `/c` it runs the rest as a command, so
    /// `&` in an argument would start a second command. To run something
    /// through cmd.exe, build the line with [`cmd::join`](crate::cmd::join) and
    /// pass it as `cmd.exe /d /s /c "<line>"`.
    CmdExe,
    /// cmd.exe: `%`. cmd.exe expands `%name%` before anything else, inside
    /// quotes too, and no escape works in every context.
    Percent,
    /// cmd.exe: `!`. cmd.exe expands `!name!` when delayed expansion is
    /// enabled, which a string cannot know, and the escape for one setting is
    /// wrong for the other.
    Exclamation,
    /// cmd.exe: a control character other than tab. A line feed ends the
    /// command, a carriage return is dropped, and Ctrl-Z ends a line in a batch
    /// file.
    ControlCharacter,
    /// cmd.exe: the line (or token) would be longer than 8,189 bytes. cmd.exe
    /// takes at most 8,191 characters per command line, refuses longer `/c`
    /// lines, and may split a longer line in a batch file and run the rest as a
    /// command.
    TooLong,
    /// PowerShell: an empty argument. Windows PowerShell 5.1 drops it.
    EmptyArgument,
    /// PowerShell: `"` in an argument. Windows PowerShell 5.1 passes it to the
    /// program without escaping it.
    QuoteInArgument,
    /// PowerShell: an argument that contains whitespace and ends with `\`.
    /// Windows PowerShell 5.1 does not escape the trailing backslash, so the
    /// argument runs into the next one.
    TrailingBackslash,
    /// PowerShell: an argument equal to `--%`. PowerShell takes it as the
    /// stop-parsing token even when it is quoted, drops it, and passes every
    /// later argument without quotes.
    StopParsingToken,
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ErrorKind::Nul => "contains a NUL character, which ends a Windows command line",
            ErrorKind::EmptyProgram => "the program is empty",
            ErrorKind::QuoteInProgram => {
                "the program contains `\"`, which cannot be escaped in a program name"
            }
            ErrorKind::BatchFile => {
                "the program is a batch file, whose arguments cmd.exe reads with other rules"
            }
            ErrorKind::CmdExe => {
                "the program is cmd.exe, which does not read its arguments with the C runtime rules"
            }
            ErrorKind::Percent => {
                "cmd.exe expands `%` even inside quotes, and no escape works in every context"
            }
            ErrorKind::Exclamation => {
                "cmd.exe expands `!` when delayed expansion is enabled, \
                 and no escape works with both settings"
            }
            ErrorKind::ControlCharacter => {
                "cmd.exe ends or changes a command at control characters"
            }
            ErrorKind::TooLong => {
                "the line would be longer than cmd.exe accepts (8,191 characters)"
            }
            ErrorKind::EmptyArgument => "Windows PowerShell 5.1 drops empty arguments to programs",
            ErrorKind::QuoteInArgument => {
                "Windows PowerShell 5.1 passes `\"` to programs without escaping it"
            }
            ErrorKind::TrailingBackslash => {
                "Windows PowerShell 5.1 does not escape the trailing backslash \
                 of an argument that contains whitespace"
            }
            ErrorKind::StopParsingToken => {
                "PowerShell treats an argument equal to `--%` as the stop-parsing token, \
                 even when it is quoted"
            }
        })
    }
}

/// Which input of [`join`](crate::msvcrt::join) was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Position {
    /// The program.
    Program,
    /// The argument at this index in `args`, counting from 0.
    Argument(usize),
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Position::Program => f.write_str("the program"),
            Position::Argument(index) => write!(f, "argument at index {index}"),
        }
    }
}

/// A refused input: the reason, which input, and where in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    kind: ErrorKind,
    position: Option<Position>,
    offset: Option<usize>,
    character: Option<char>,
}

impl Error {
    /// An error that is not about one character.
    pub(crate) fn new(kind: ErrorKind) -> Error {
        Error {
            kind,
            position: None,
            offset: None,
            character: None,
        }
    }

    /// An error about the character `character` at byte `offset`.
    pub(crate) fn at_char(kind: ErrorKind, offset: usize, character: char) -> Error {
        Error {
            kind,
            position: None,
            offset: Some(offset),
            character: Some(character),
        }
    }

    /// Records which input of `join` was refused.
    pub(crate) fn at(mut self, position: Position) -> Error {
        self.position = Some(position);
        self
    }

    /// Why the input was refused.
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// Which input of `join` was refused. `None` for errors from `quote`.
    pub fn position(&self) -> Option<Position> {
        self.position
    }

    /// The byte offset of the refused character in the refused string, when
    /// the error is about one character.
    pub fn offset(&self) -> Option<usize> {
        self.offset
    }

    /// The refused character, when the error is about one character.
    pub fn character(&self) -> Option<char> {
        self.character
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(position) = self.position {
            write!(f, "{position}: ")?;
        }
        write!(f, "{}", self.kind)?;
        if let (Some(character), Some(offset)) = (self.character, self.offset) {
            write!(f, " (found {character:?} at byte {offset})")?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_names_position_character_and_offset() {
        let error = Error::at_char(ErrorKind::Percent, 3, '%').at(Position::Argument(2));
        let text = error.to_string();
        assert!(
            text.starts_with("argument at index 2: cmd.exe expands `%`"),
            "{text}"
        );
        assert!(text.ends_with("(found '%' at byte 3)"), "{text}");
    }

    #[test]
    fn display_without_position_or_character() {
        let error = Error::new(ErrorKind::EmptyProgram);
        assert_eq!(error.to_string(), "the program is empty");
        let error = Error::new(ErrorKind::BatchFile).at(Position::Program);
        assert!(
            error
                .to_string()
                .starts_with("the program: the program is a batch file")
        );
    }

    #[test]
    fn accessors() {
        let error = Error::at_char(ErrorKind::ControlCharacter, 1, '\n').at(Position::Program);
        assert_eq!(error.kind(), ErrorKind::ControlCharacter);
        assert_eq!(error.position(), Some(Position::Program));
        assert_eq!(error.offset(), Some(1));
        assert_eq!(error.character(), Some('\n'));
        assert!(error.to_string().contains(r"'\n'"));
    }
}
