//! Known hard inputs: what broke real tools, what the probe looked at, and the
//! Review Focus cases of the implementation plan.

/// Hard arguments. Some are refused by some modules.
pub fn hard_args() -> Vec<String> {
    [
        // Empty, whitespace, padding.
        "",
        " ",
        "  a ",
        "\t",
        "a b",
        "a\tb",
        "a  b",
        // Quotes and backslashes.
        "\"",
        "\"\"",
        "a\"b",
        "a \"b c\" d",
        "\\",
        "\\\\",
        "a\\",
        "a b\\",
        "a b\\\\",
        "a\\\"b",
        "a\\\\\"b",
        "\\\"",
        r"C:\Program Files\",
        r"C:\Program Files",
        r"C:\dir\",
        "end\"",
        // cmd.exe operators and escapes.
        "&",
        "a&b",
        "a b&c",
        "|",
        "<",
        ">",
        "(",
        ")",
        "(x)",
        "^",
        "^^",
        "a^b",
        "@",
        "@x",
        ",x",
        ";x",
        "=x",
        "a=b",
        "a,b;c",
        "a & b | c",
        // Expansion characters.
        "%",
        "%PATH%",
        "100%",
        "!",
        "!x!",
        "hi!",
        "%%cd:~,%",
        // PowerShell syntax that must stay literal.
        "'",
        "it's",
        "\u{2018}\u{2019}\u{201a}\u{201b}",
        "a\u{2019}b",
        "$x",
        "$env:PATH",
        "`n",
        "`",
        "--%",
        "--%x",
        "-%",
        "--",
        "-",
        "/c",
        "/?",
        "-Command",
        "-x:y z",
        "-x.y",
        "@(1)",
        "$(calc)",
        "a;calc",
        // Wildcards and other punctuation.
        "*",
        "*.txt",
        "?",
        "a?b",
        "~",
        "#c",
        "{x}",
        "[x]",
        // Unicode whitespace, with and without a trailing backslash.
        "a\u{a0}b",
        "a\u{a0}b\\",
        "a\u{3000}b",
        "a\u{3000}b\\",
        "a\u{180e}b",
        "a\u{180e}b\\",
        "a\u{85}b",
        "a\u{2028}b",
        // Other Unicode.
        "日本語",
        "日本 語",
        "é",
        "e\u{301}",
        "\u{ff02}",
        "\u{ff3c}",
        "¥",
        "\u{1f600}",
        "a\u{1f600} b",
        // Bytes that a code page other than UTF-8 misreads as quotes: U+00D1 is
        // C3 91 in UTF-8, and 0x91 is U+2018 in code page 1252; U+3041 ends in
        // 0x81, which pairs with the next byte in code page 932.
        "\u{d1};calc;#",
        "\u{3041}e",
        "\u{d1}x y",
        // Control characters.
        "\n",
        "a\nb",
        "a\rb",
        "\r\n",
        "\u{1a}",
        "a\u{1}b",
        "\u{b}",
        "\0",
        "a\0b",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

/// Hard programs (paths only; the Windows harness uses real copies instead).
pub fn hard_programs() -> Vec<String> {
    [
        r"C:\Program Files\x.exe",
        r"C:\Users\alice&bob\x.exe",
        r"C:\a (b)\x.exe",
        r"C:\a^b\x.exe",
        r"C:\a$b\x.exe",
        r"C:\a%b%\x.exe",
        r"C:\a!b!\x.exe",
        r"C:\o'brien\x.exe",
        "C:\\a\u{2019}b\\x.exe",
        r"C:\a[b]\x.exe",
        r"C:\a`b\x.exe",
        r"C:\a;b,c=d\x.exe",
        r"C:\dir\",
        "x.exe",
        "x",
        "x.bat",
        "x.CMD. ",
        "a\"b.exe",
        "",
        "a\0.exe",
        "C:\\a\nb\\x.exe",
        r"C:\Windows\System32\cmd.exe",
        "cmd",
        r"C:\t\run.bat\.",
        r"C:\t\run.bat\x\..",
        "C:\\Users\\\u{5c71}\u{7530}\\x.exe",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

/// Program paths built to probe the batch-file and cmd.exe checks: each of a
/// few prefixes, names and suffixes (`.`/`..` segments, trailing dots and
/// spaces, alternate data streams), combined.
pub fn tricky_programs() -> Vec<String> {
    const PREFIXES: [&str; 7] = [r"C:\t\", "C:", "", r"\\?\C:\t\", r".\", r"..\", "C:/t/"];
    const NAMES: [&str; 10] = [
        "run.bat",
        "RUN.CMD",
        "cmd.exe",
        "cmd",
        "CMD.EXE",
        "x.exe",
        "run.batch",
        "cmd.exe.exe",
        "bat",
        ".bat",
    ];
    const SUFFIXES: [&str; 22] = [
        "",
        ".",
        "..",
        " ",
        ". .",
        "...",
        r"\.",
        r"\..",
        r"\x\..",
        r"\x\..\.",
        r"\.\",
        r"\. ",
        r"\.. ",
        r"\...",
        "::$DATA",
        ":s",
        r".\",
        r"\",
        "/.",
        "/x/..",
        r"\x.exe\..",
        r"\x.exe",
    ];
    let mut out = Vec::with_capacity(PREFIXES.len() * NAMES.len() * SUFFIXES.len());
    for prefix in PREFIXES {
        for name in NAMES {
            for suffix in SUFFIXES {
                out.push(format!("{prefix}{name}{suffix}"));
            }
        }
    }
    out
}
