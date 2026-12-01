//! A small seeded generator of programs and arguments.
//!
//! The alphabet leans on the characters that matter to the readers. For each
//! module, most cases avoid the characters that module refuses, so that enough
//! cases reach the readers; the rest may contain anything.

use crate::oracle::Module;

/// SplitMix64.
pub struct Rng(u64);

/// Characters with weights.
const ALPHABET: &[(u32, &[char])] = &[
    (30, &['a', 'b', 'c', 'x', 'y', 'z', 'A', 'Z', '0', '1', '9']),
    (8, &['"']),
    (10, &['\\']),
    (8, &[' ']),
    (2, &['\t']),
    (10, &['^', '&', '|', '<', '>', '(', ')']),
    (3, &['%', '!']),
    (4, &['\'', '\u{2018}', '\u{2019}', '\u{201a}', '\u{201b}']),
    (
        8,
        &[
            '$', '`', ',', ';', '=', '*', '?', '@', '#', '{', '}', '[', ']', '~', '+', '-', '.',
            '/', ':',
        ],
    ),
    (2, &['\u{a0}', '\u{3000}', '\u{180e}', '\u{85}', '\u{2028}']),
    (
        3,
        &[
            'é',
            '日',
            '\u{ff02}',
            '\u{ff3c}',
            '¥',
            '\u{1f600}',
            '\u{301}',
        ],
    ),
    (1, &['\n', '\r', '\u{1a}', '\u{b}', '\u{1}']),
];

/// Whole arguments that are picked as they are.
const SPECIAL_ARGS: &[&str] = &[
    "", "--%", "-", "--", "/c", "/?", "%PATH%", "!x!", " ", "\\", "\\\\", "\"", "a b\\", "a\\\"b",
    "\0", "--%x", "-Command",
];

/// Program paths with characters that matter to the readers.
const PROGRAMS: &[&str] = &[
    r"C:\Program Files\Tool\tool.exe",
    r"C:\Users\alice&bob\bin\tool.exe",
    r"C:\Users\a (b)\tool.exe",
    r"C:\Users\a^b$c@d\tool.exe",
    r"C:\Users\o'brien\tool.exe",
    "C:\\Users\\a\u{2019}b\\tool.exe",
    r"C:\Users\a`b;c,d=e+f#g{h}i[j]k~\tool.exe",
    r"C:\Users\%USERNAME%\tool.exe",
    r"C:\Users\a!b!\tool.exe",
    r"C:\dir\",
    "tool.exe",
    "tool",
    r"C:\x\run.bat",
    r"C:\x\run.CMD. ",
    r"C:\x\run.bat\.",
    r"C:\Windows\System32\cmd.exe",
    "cmd",
    "C:\\Users\\\u{5c71}\u{7530}\\tool.exe",
    "a\"b.exe",
    "",
];

impl Rng {
    /// A generator for `seed`.
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in `0..n`.
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }

    /// True with probability `percent` / 100.
    pub fn chance(&mut self, percent: u64) -> bool {
        self.next_u64() % 100 < percent
    }

    /// One character from the weighted alphabet.
    pub fn char(&mut self) -> char {
        let total: u32 = ALPHABET.iter().map(|(w, _)| w).sum();
        let mut pick = (self.next_u64() % u64::from(total)) as u32;
        for (weight, chars) in ALPHABET {
            if pick < *weight {
                return chars[self.below(chars.len())];
            }
            pick -= weight;
        }
        unreachable!()
    }

    /// A string of up to `max_len` characters; a NUL now and then.
    pub fn string(&mut self, max_len: usize) -> String {
        let len = self.below(max_len + 1);
        let mut s: String = (0..len).map(|_| self.char()).collect();
        if self.chance(1) {
            let at = s
                .char_indices()
                .map(|(i, _)| i)
                .nth(self.below(s.chars().count() + 1));
            s.insert(at.unwrap_or(s.len()), '\0');
        }
        s
    }

    /// An argument; mostly free of what `module` refuses.
    pub fn arg(&mut self, module: Module) -> String {
        let clean = self.chance(85);
        loop {
            let arg = if self.chance(10) {
                SPECIAL_ARGS[self.below(SPECIAL_ARGS.len())].to_owned()
            } else {
                self.string(12)
            };
            let refused = crate::oracle::expected(module, "tool.exe", std::slice::from_ref(&arg));
            if !clean || refused.is_none() {
                return arg;
            }
        }
    }

    /// Zero to six arguments.
    pub fn args(&mut self, module: Module) -> Vec<String> {
        let count = self.below(7);
        (0..count).map(|_| self.arg(module)).collect()
    }

    /// A program: mostly one of the fixed paths, sometimes a random one;
    /// mostly free of what `module` refuses.
    pub fn program(&mut self, module: Module) -> String {
        let clean = self.chance(90);
        loop {
            let program = if self.chance(60) {
                PROGRAMS[self.below(PROGRAMS.len())].to_owned()
            } else if self.chance(50) {
                static TRICKY: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
                let tricky = TRICKY.get_or_init(crate::cases::tricky_programs);
                tricky[self.below(tricky.len())].clone()
            } else {
                format!(r"C:\{}\tool.exe", self.string(10))
            };
            let refused = crate::oracle::expected(module, &program, &[]);
            if !clean || refused.is_none() {
                return program;
            }
        }
    }
}
