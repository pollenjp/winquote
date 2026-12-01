//! Independent re-implementations of the three readers.
//!
//! They model only what the crate relies on, and each behavior was checked on
//! Windows (see the spec, section 6.1). The Windows round trips in
//! `tests/windows.rs` check the crate against the real readers; these models
//! let the same properties run fast on any platform.

/// The C runtime's command-line parser.
pub mod crt {
    /// Splits a command line into argv (argv\[0\] included).
    ///
    /// `pre2008 == false` follows the Microsoft C runtime since 2008 and the
    /// Universal C runtime. `pre2008 == true` follows the older rules (also in
    /// `msvcrt.dll`), which differ only for `""` inside a quoted section: the
    /// newer rules emit `"` and stay quoted, the older ones emit `"` and leave
    /// the quoted section.
    pub fn parse(line: &str, pre2008: bool) -> Vec<String> {
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        let mut argv = Vec::new();

        // argv[0]: quotes toggle, backslashes are literal, unquoted space or tab ends it.
        let mut arg0 = String::new();
        let mut in_quotes = false;
        while i < chars.len() {
            let c = chars[i];
            i += 1;
            if c == '"' {
                in_quotes = !in_quotes;
            } else if !in_quotes && (c == ' ' || c == '\t') {
                break;
            } else {
                arg0.push(c);
            }
        }
        argv.push(arg0);

        loop {
            while i < chars.len() && (chars[i] == ' ' || chars[i] == '\t') {
                i += 1;
            }
            if i >= chars.len() {
                return argv;
            }
            let mut arg = String::new();
            let mut in_quotes = false;
            loop {
                let mut backslashes = 0;
                while i < chars.len() && chars[i] == '\\' {
                    backslashes += 1;
                    i += 1;
                }
                if i < chars.len() && chars[i] == '"' {
                    arg.extend(std::iter::repeat_n('\\', backslashes / 2));
                    if backslashes % 2 == 1 {
                        arg.push('"');
                        i += 1;
                    } else if in_quotes && chars.get(i + 1) == Some(&'"') {
                        arg.push('"');
                        i += 2;
                        if pre2008 {
                            in_quotes = false;
                        }
                    } else {
                        in_quotes = !in_quotes;
                        i += 1;
                    }
                    continue;
                }
                arg.extend(std::iter::repeat_n('\\', backslashes));
                match chars.get(i) {
                    None => break,
                    Some(&c) if !in_quotes && (c == ' ' || c == '\t') => break,
                    Some(&c) => {
                        arg.push(c);
                        i += 1;
                    }
                }
            }
            argv.push(arg);
        }
    }
}

/// cmd.exe.
pub mod cmd {
    /// What cmd.exe runs for `cmd /c <rest>` (or `/s /c` when `s_flag`).
    ///
    /// From `cmd /?`: without `/s`, the quotes are kept when there are exactly
    /// two quote characters, no special character between them, whitespace
    /// between them, and the text between them names an executable
    /// (`names_executable`, which a string cannot know). Otherwise, if the first
    /// character is a quote, it and the last quote of the line are removed.
    pub fn slash_c(rest: &str, s_flag: bool, names_executable: bool) -> String {
        if !s_flag && rest.matches('"').count() == 2 && names_executable {
            let first = rest.find('"').expect("two quotes");
            let last = rest.rfind('"').expect("two quotes");
            let between = &rest[first + 1..last];
            let special = between.contains(['&', '<', '>', '(', ')', '@', '^', '|']);
            let whitespace = between.contains([' ', '\t']);
            if !special && whitespace {
                return rest.to_owned();
            }
        }
        let trimmed = rest.trim_start_matches([' ', '\t']);
        match trimmed.strip_prefix('"') {
            Some(after_first) => match after_first.rfind('"') {
                Some(last) => format!("{}{}", &after_first[..last], &after_first[last + 1..]),
                None => after_first.to_owned(),
            },
            None => rest.to_owned(),
        }
    }

    /// How cmd.exe reads one command line that should start one external
    /// program, and the command line it hands to that program.
    ///
    /// Removes a leading `@`; inside quotes everything is literal; outside
    /// quotes `^` escapes the next character. Returns an error for anything
    /// that would not start exactly one program unchanged: `%` or `!` (may be
    /// expanded), a control character other than tab, an unescaped operator
    /// outside quotes, a trailing caret, or a program that is not a quoted
    /// name followed by whitespace.
    pub fn run(line: &str) -> Result<String, String> {
        let line = line.trim_start_matches([' ', '\t']);
        let line = line.strip_prefix('@').unwrap_or(line);
        let mut out = String::new();
        let mut in_quotes = false;
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            match c {
                '%' | '!' => return Err(format!("{c:?} may be expanded")),
                '\t' => out.push(c),
                '\0'..='\u{1f}' => return Err(format!("control character {c:?}")),
                '"' => {
                    in_quotes = !in_quotes;
                    out.push(c);
                }
                _ if in_quotes => out.push(c),
                '^' => match chars.next() {
                    Some(next) => out.push(next),
                    None => return Err("trailing caret".to_owned()),
                },
                '&' | '|' | '<' | '>' | '(' | ')' => {
                    return Err(format!("unescaped operator {c:?}"));
                }
                _ => out.push(c),
            }
        }
        let after_open = out.strip_prefix('"').ok_or("the program is not quoted")?;
        let close = after_open
            .find('"')
            .ok_or("the program quote is not closed")?;
        match after_open[close + 1..].chars().next() {
            None | Some(' ') | Some('\t') => Ok(out),
            Some(c) => Err(format!("{c:?} right after the program")),
        }
    }
}

/// PowerShell.
pub mod ps {
    use super::crt;

    /// The five characters PowerShell reads as a single quote.
    pub fn is_single_quote(c: char) -> bool {
        matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}')
    }

    /// The start of the program when it picks a spelling by version.
    pub const BY_VERSION: &str = "$(if ($PSVersionTable.PSVersion.Major -lt 6) {";
    /// Between the two spellings.
    pub const ELSE_LITERAL: &str =
        "} else {Microsoft.PowerShell.Management\\Get-Item -LiteralPath ";

    /// Reads `& <program>( <string>)*`, where each string is a single-quoted
    /// literal or a subexpression `$(…)` concatenating literals and
    /// `[char]0xXXXX` that starts with a literal, as PowerShell evaluates them.
    /// In a literal, a quote character followed by another quote character
    /// stands for the second one; a lone one ends the literal.
    ///
    /// The program is a string or [`BY_VERSION`] `<string>` [`ELSE_LITERAL`]
    /// `<string>})`. Windows PowerShell 5.1 reads the program string as a
    /// wildcard pattern, so it must be a pattern that only the named path
    /// matches: every wildcard character escaped. PowerShell 7 reads the
    /// string after `-LiteralPath` as it is. Both readings must name the same
    /// path, which is returned.
    ///
    /// Also checks that the code is printable ASCII, so that no code page can
    /// read it differently.
    pub fn invocation(code: &str) -> Result<(String, Vec<String>), String> {
        if let Some(c) = code.chars().find(|c| !(' '..='~').contains(c)) {
            return Err(format!("{c:?} is not printable ASCII"));
        }
        let rest = code.strip_prefix("& ").ok_or("no call operator")?;
        let chars: Vec<char> = rest.chars().collect();
        let mut i = 0;
        let program = program(&chars, &mut i)?;
        let mut items = Vec::new();
        loop {
            match chars.get(i) {
                None => break,
                Some(' ') => i += 1,
                Some(c) => return Err(format!("expected a space at char {i}, found {c:?}")),
            }
            items.push(string(&chars, &mut i)?);
        }
        Ok((program, items))
    }

    fn expect(chars: &[char], i: &mut usize, text: &str) -> Result<(), String> {
        let want: Vec<char> = text.chars().collect();
        if !chars[*i..].starts_with(&want) {
            return Err(format!("expected {text:?} at char {i}"));
        }
        *i += want.len();
        Ok(())
    }

    fn program(chars: &[char], i: &mut usize) -> Result<String, String> {
        let by_version: Vec<char> = BY_VERSION.chars().collect();
        if !chars[*i..].starts_with(&by_version) {
            let path = string(chars, i)?;
            unescape_pattern(&path)
                .ok()
                .filter(|read| *read == path)
                .ok_or_else(|| format!("5.1 reads {path:?} as a wildcard pattern"))?;
            return Ok(path);
        }
        *i += by_version.len();
        let pattern = string(chars, i)?;
        expect(chars, i, ELSE_LITERAL)?;
        let literal = string(chars, i)?;
        expect(chars, i, "})")?;
        let read51 = unescape_pattern(&pattern)?;
        if read51 != literal {
            return Err(format!(
                "5.1 starts {read51:?}, PowerShell 7 starts {literal:?}"
            ));
        }
        Ok(literal)
    }

    /// The one path a wildcard pattern matches, if it matches only one:
    /// a backtick makes the next character literal, and `*`, `?`, `[` and `]`
    /// must all be escaped.
    pub fn unescape_pattern(pattern: &str) -> Result<String, String> {
        let mut out = String::new();
        let mut chars = pattern.chars();
        while let Some(c) = chars.next() {
            match c {
                '`' => out.push(chars.next().ok_or("a backtick at the end")?),
                '*' | '?' | '[' | ']' => {
                    return Err(format!("unescaped {c:?} in the pattern {pattern:?}"));
                }
                _ => out.push(c),
            }
        }
        Ok(out)
    }

    fn string(chars: &[char], i: &mut usize) -> Result<String, String> {
        if !chars[*i..].starts_with(&['$', '(']) {
            return literal(chars, i);
        }
        *i += 2;
        if !chars.get(*i).copied().is_some_and(is_single_quote) {
            return Err("a concatenation must start with a literal".to_owned());
        }
        let mut units: Vec<u16> = Vec::new();
        loop {
            if chars.get(*i).copied().is_some_and(is_single_quote) {
                units.extend(literal(chars, i)?.encode_utf16());
            } else if chars[*i..].starts_with(&['[', 'c', 'h', 'a', 'r', ']', '0', 'x']) {
                *i += 8;
                let hex: String = chars
                    .get(*i..*i + 4)
                    .ok_or("short [char] cast")?
                    .iter()
                    .collect();
                units.push(u16::from_str_radix(&hex, 16).map_err(|e| format!("{hex}: {e}"))?);
                *i += 4;
            } else {
                return Err(format!("expected a literal or a [char] cast at char {i}"));
            }
            match chars.get(*i) {
                Some('+') => *i += 1,
                Some(')') => {
                    *i += 1;
                    break;
                }
                other => return Err(format!("expected + or ) at char {i}, found {other:?}")),
            }
        }
        String::from_utf16(&units).map_err(|e| format!("invalid UTF-16: {e}"))
    }

    fn literal(chars: &[char], i: &mut usize) -> Result<String, String> {
        if !chars.get(*i).copied().is_some_and(is_single_quote) {
            return Err(format!("expected a literal at char {i}"));
        }
        *i += 1;
        let mut value = String::new();
        loop {
            let c = *chars.get(*i).ok_or("unterminated literal")?;
            if is_single_quote(c) {
                match chars.get(*i + 1) {
                    Some(&next) if is_single_quote(next) => {
                        value.push(next);
                        *i += 2;
                    }
                    _ => {
                        *i += 1;
                        return Ok(value);
                    }
                }
            } else {
                value.push(c);
                *i += 1;
            }
        }
    }

    /// How PowerShell builds a native program's arguments.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Mode {
        /// Windows PowerShell 5.1 (.NET Framework).
        Legacy51,
        /// PowerShell 7 with `$PSNativeCommandArgumentPassing = 'Legacy'`.
        Legacy7,
        /// PowerShell 7.3+ `Standard` (and `Windows` for ordinary programs).
        Standard,
    }

    /// All modes.
    pub const MODES: [Mode; 3] = [Mode::Legacy51, Mode::Legacy7, Mode::Standard];

    /// .NET's `char.IsWhiteSpace` for one UTF-16 code unit. The .NET Framework
    /// may use Unicode data older than 6.3, where U+180E was a space.
    fn is_white(unit: u16, mode: Mode) -> bool {
        match char::from_u32(u32::from(unit)) {
            Some(c) => c.is_whitespace() || (mode == Mode::Legacy51 && c == '\u{180e}'),
            None => false,
        }
    }

    /// PowerShell's `NeedQuotes`: whitespace outside a pair of unescaped quotes.
    fn need_quotes(value: &str, mode: Mode) -> bool {
        let mut quotes = 0;
        let mut after_backslash = false;
        let mut need = false;
        for unit in value.encode_utf16() {
            if unit == u16::from(b'"') && !after_backslash {
                quotes += 1;
            } else if is_white(unit, mode) && quotes % 2 == 0 {
                need = true;
            }
            after_backslash = unit == u16::from(b'\\');
        }
        need
    }

    /// .NET's `PasteArguments.AppendArgument`.
    fn paste(value: &str) -> String {
        let simple = !value.is_empty()
            && !value
                .encode_utf16()
                .any(|u| u == u16::from(b'"') || is_white(u, Mode::Standard));
        if simple {
            return value.to_owned();
        }
        let mut out = String::from("\"");
        let mut backslashes = 0;
        for c in value.chars() {
            match c {
                '\\' => backslashes += 1,
                '"' => {
                    out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                    out.push('"');
                    backslashes = 0;
                }
                _ => {
                    out.extend(std::iter::repeat_n('\\', backslashes));
                    out.push(c);
                    backslashes = 0;
                }
            }
        }
        out.extend(std::iter::repeat_n('\\', backslashes * 2));
        out.push('"');
        out
    }

    /// The argument part of the command line PowerShell builds for a native
    /// program from argument values.
    ///
    /// A value equal to `--%` is dropped and turns later values verbatim
    /// (Legacy: appended raw; Standard: split on spaces), as observed in 5.1
    /// and 7.6. Legacy drops empty values and wraps values that need quotes in
    /// `"…"` without escaping; 7.x Legacy doubles trailing backslashes, 5.1
    /// does not.
    pub fn native(values: &[String], mode: Mode) -> String {
        let mut parts: Vec<String> = Vec::new();
        let mut verbatim = false;
        for value in values {
            if value == "--%" {
                verbatim = true;
                continue;
            }
            if verbatim {
                if !value.is_empty() {
                    parts.push(value.clone());
                }
                continue;
            }
            match mode {
                Mode::Legacy51 | Mode::Legacy7 => {
                    if value.is_empty() {
                        continue;
                    }
                    if need_quotes(value, mode) {
                        let mut part = format!("\"{value}");
                        if mode == Mode::Legacy7 {
                            let trailing = value.chars().rev().take_while(|&c| c == '\\').count();
                            part.extend(std::iter::repeat_n('\\', trailing));
                        }
                        part.push('"');
                        parts.push(part);
                    } else {
                        parts.push(value.clone());
                    }
                }
                Mode::Standard => parts.push(paste(value)),
            }
        }
        parts.join(" ")
    }

    /// The argv a native program's C runtime reads when PowerShell starts
    /// `program` with `values` in `mode` (argv\[0\] included; .NET always
    /// quotes the program).
    pub fn argv(program: &str, values: &[String], mode: Mode) -> Vec<String> {
        let args = native(values, mode);
        let line = if args.is_empty() {
            format!("\"{program}\"")
        } else {
            format!("\"{program}\" {args}")
        };
        crt::parse(&line, false)
    }
}
