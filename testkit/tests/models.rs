//! The crate against the reader models, on every platform.

use testkit::cases::{hard_args, hard_programs};
use testkit::models::{cmd, crt, ps};
use testkit::oracle::{self, MODULES, Module};
use testkit::random::Rng;

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn crt_model_matches_observations() {
    assert_eq!(
        crt::parse(r#""x" "a b\\" c"#, false),
        strings(&["x", r"a b\", "c"])
    );
    // What Windows PowerShell 5.1 produced for 'a b\' 'c\'.
    assert_eq!(
        crt::parse(r#""p" "a b\" c\"#, false),
        strings(&["p", r#"a b" c\"#])
    );
    // `""` inside quotes: the one place where the old and new rules differ.
    assert_eq!(
        crt::parse(r#""p" "a""b c""#, false),
        strings(&["p", r#"a"b c"#])
    );
    assert_eq!(
        crt::parse(r#""p" "a""b c""#, true),
        strings(&["p", r#"a"b"#, "c"])
    );
    assert_eq!(
        crt::parse(r#""C:\a b\x.exe"  "" x"#, false),
        strings(&[r"C:\a b\x.exe", "", "x"])
    );
    assert_eq!(crt::parse(r#"p a\\\"b"#, false), strings(&["p", r#"a\"b"#]));
}

#[test]
fn powershell_model_matches_observations() {
    use ps::Mode::{Legacy7, Legacy51, Standard};
    let v = |items: &[&str]| strings(items);
    assert_eq!(
        ps::argv("p", &v(&["a b\\", "c\\"]), Legacy51),
        v(&["p", "a b\" c\\"])
    );
    assert_eq!(
        ps::argv("p", &v(&["a b\\", "c\\"]), Legacy7),
        v(&["p", "a b\\", "c\\"])
    );
    assert_eq!(
        ps::argv("p", &v(&["a b\\", "c\\"]), Standard),
        v(&["p", "a b\\", "c\\"])
    );
    assert_eq!(ps::argv("p", &v(&["", "x"]), Legacy51), v(&["p", "x"]));
    assert_eq!(ps::argv("p", &v(&["", "x"]), Standard), v(&["p", "", "x"]));
    assert_eq!(
        ps::argv("p", &v(&["a\"b", "c \"d e\" f"]), Legacy51),
        v(&["p", "ab c", "d e", "f"])
    );
    assert_eq!(
        ps::argv("p", &v(&["a\"b", "c \"d e\" f"]), Standard),
        v(&["p", "a\"b", "c \"d e\" f"])
    );
    for mode in ps::MODES {
        assert_eq!(
            ps::argv("p", &v(&["--%", "a b"]), mode),
            v(&["p", "a", "b"])
        );
        assert_eq!(ps::argv("p", &v(&["a b", "--%"]), mode), v(&["p", "a b"]));
    }
    assert_eq!(
        ps::argv("p", &v(&["a\u{a0}b\\"]), Legacy51),
        v(&["p", "a\u{a0}b\""])
    );

    assert_eq!(
        ps::invocation("& 'p' $('a'+[char]0x2019+'b') 'it''s' $(''+[char]0xD83D+[char]0xDE00)"),
        Ok(("p".to_owned(), v(&["a\u{2019}b", "it's", "\u{1f600}"])))
    );
    assert_eq!(
        ps::invocation("& $('C:\\'+[char]0x65E5+'\\x.exe') 'a'"),
        Ok(("C:\\\u{65e5}\\x.exe".to_owned(), v(&["a"])))
    );
    assert!(ps::invocation("& 'p' 'a'b'").is_err());
    // Not printable ASCII: a code page could read it differently.
    assert!(ps::invocation("& 'p' 'a\u{2019}\u{2019}b'").is_err());
    // `[char] + [char]` adds numbers in PowerShell.
    assert!(ps::invocation("& 'p' $([char]0x41+[char]0x42)").is_err());
    assert!(ps::invocation("'p' 'a'").is_err());

    // A program with wildcard characters: 5.1 reads a pattern, 7 a literal.
    let by_version = |pattern: &str, literal: &str| {
        format!(
            "& {}{pattern}{}{literal}}}) 'a'",
            ps::BY_VERSION,
            ps::ELSE_LITERAL
        )
    };
    assert_eq!(
        ps::invocation(&by_version(r"'C:\q`[1`]\x.exe'", r"'C:\q[1]\x.exe'")),
        Ok((r"C:\q[1]\x.exe".to_owned(), v(&["a"])))
    );
    // 5.1 would read an unescaped `[` as a pattern.
    assert!(ps::invocation(r"& 'C:\q[1]\x.exe' 'a'").is_err());
    assert!(ps::invocation(r"& 'C:\a`b\x.exe' 'a'").is_err());
    assert!(ps::invocation(&by_version(r"'C:\q[1]\x.exe'", r"'C:\q[1]\x.exe'")).is_err());
    // The two spellings must name the same file.
    assert!(ps::invocation(&by_version(r"'C:\q`[1`]\x.exe'", r"'C:\q[2]\x.exe'")).is_err());
    assert_eq!(ps::unescape_pattern("a```[b`]"), Ok("a`[b]".to_owned()));
    assert!(ps::unescape_pattern("a`").is_err());
}

#[test]
fn cmd_model_matches_observations() {
    // The original bug: without `@`, `/c S` strips the protecting quote.
    let bare = r#""C:\a&b\x.exe" ^"x y^" a^&b"#;
    let stripped = cmd::slash_c(bare, false, false);
    assert_eq!(stripped, r#"C:\a&b\x.exe" ^"x y^ a^&b"#);
    assert!(cmd::run(&stripped).is_err());
    // With `@`, every form leaves the line intact.
    let at = format!("@{bare}");
    assert_eq!(cmd::slash_c(&at, false, false), at);
    assert_eq!(cmd::slash_c(&at, true, false), at);
    assert_eq!(cmd::slash_c(&format!("\"{at}\""), true, false), at);
    assert_eq!(cmd::slash_c(&format!("\"{at}\""), false, true), at);

    assert_eq!(
        cmd::run(r#"@"C:\x.exe" ^"a b^" a^&b ^^"#),
        Ok(r#""C:\x.exe" "a b" a&b ^"#.to_owned())
    );
    assert!(cmd::run(r#""C:\x.exe" a&b"#).is_err());
    assert!(cmd::run(r#""C:\x.exe" %PATH%"#).is_err());
    assert!(cmd::run(r#""C:\x.exe"x"#).is_err());
    assert!(cmd::run(r#""C:\x.exe" a^"#).is_err());
}

/// Checks one case; returns a description of the failure, if any.
fn check(module: Module, program: &str, args: &[String]) -> Result<(), String> {
    let expected = oracle::expected(module, program, args);
    let line = match (module.join(program, args), expected) {
        (Err(error), Some(kind)) if error.kind() == kind => return Ok(()),
        (Err(error), expected) => {
            return Err(format!(
                "join refused with {:?}, expected {expected:?}",
                error.kind()
            ));
        }
        (Ok(line), Some(kind)) => return Err(format!("join returned {line:?}, expected {kind:?}")),
        (Ok(line), None) => line,
    };

    // `quote` must give the token `join` uses.
    for arg in args {
        let token = match module {
            Module::Msvcrt => winquote::msvcrt::quote(arg),
            Module::Cmd => winquote::cmd::quote(arg),
            Module::PowerShell => winquote::powershell::quote(arg),
        }
        .map_err(|error| format!("quote({arg:?}) refused with {:?}", error.kind()))?;
        if !line.contains(&token) {
            return Err(format!("quote({arg:?}) = {token:?} is not in {line:?}"));
        }
    }

    let mut want = vec![program.to_owned()];
    want.extend(args.iter().cloned());
    match module {
        Module::Msvcrt => {
            for pre2008 in [false, true] {
                let got = crt::parse(&line, pre2008);
                if got != want {
                    return Err(format!("{line:?} parses (pre2008 {pre2008}) to {got:?}"));
                }
            }
        }
        Module::Cmd => {
            for (rest, s_flag) in [
                (format!("\"{line}\""), true),
                (format!("\"{line}\""), false),
                (line.clone(), false),
                (line.clone(), true),
            ] {
                for names_executable in [false, true] {
                    let got = cmd::slash_c(&rest, s_flag, names_executable);
                    if got != line {
                        return Err(format!("/c {rest:?} (s {s_flag}) runs {got:?}"));
                    }
                }
            }
            let passed = cmd::run(&line).map_err(|why| format!("cmd.exe reads {line:?}: {why}"))?;
            for pre2008 in [false, true] {
                let got = crt::parse(&passed, pre2008);
                if got != want {
                    return Err(format!("{line:?} reaches the program as {got:?}"));
                }
            }
        }
        Module::PowerShell => {
            let (got_program, got_args) =
                ps::invocation(&line).map_err(|why| format!("PowerShell reads {line:?}: {why}"))?;
            if got_program != program || got_args != args {
                return Err(format!(
                    "{line:?} tokenizes to {got_program:?} {got_args:?}"
                ));
            }
            for mode in ps::MODES {
                let got = ps::argv(program, args, mode);
                if got != want {
                    return Err(format!(
                        "{line:?} reaches the program ({mode:?}) as {got:?}"
                    ));
                }
            }
        }
    }
    Ok(())
}

#[test]
fn hard_cases() {
    let mut failures = Vec::new();
    let args = hard_args();
    for module in MODULES {
        for program in hard_programs() {
            for arg in &args {
                let case = [arg.clone()];
                if let Err(why) = check(module, &program, &case) {
                    failures.push(format!("{module:?} {program:?} {case:?}: {why}"));
                }
            }
            // All arguments this module accepts, at once.
            let accepted: Vec<String> = args
                .iter()
                .filter(|a| oracle::expected(module, "x.exe", std::slice::from_ref(a)).is_none())
                .cloned()
                .collect();
            if let Err(why) = check(module, &program, &accepted) {
                failures.push(format!("{module:?} {program:?} (all accepted): {why}"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn random_cases() {
    const CASES: usize = 20_000;
    let mut failures = Vec::new();
    for seed in testkit::seeds() {
        for module in MODULES {
            let mut rng = Rng::new(seed ^ module as u64);
            let mut accepted = 0;
            for index in 0..CASES {
                let program = rng.program(module);
                let args = rng.args(module);
                if oracle::expected(module, &program, &args).is_none() {
                    accepted += 1;
                }
                if let Err(why) = check(module, &program, &args) {
                    failures.push(format!(
                        "seed {seed:#x} {module:?} case {index}: {program:?} {args:?}: {why}"
                    ));
                }
            }
            assert!(
                accepted > CASES / 3,
                "{module:?}: only {accepted} accepted cases"
            );
        }
    }
    let shown: Vec<&String> = failures.iter().take(20).collect();
    assert!(
        failures.is_empty(),
        "{} failures, first ones:\n{shown:#?}",
        failures.len()
    );
}

#[test]
fn tricky_programs() {
    let mut failures = Vec::new();
    for module in MODULES {
        for program in testkit::cases::tricky_programs() {
            let case = ["x".to_owned()];
            if let Err(why) = check(module, &program, &case) {
                failures.push(format!("{module:?} {program:?}: {why}"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
