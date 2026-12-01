//! Throwaway probe: runs hand-written command lines through the real cmd.exe,
//! powershell.exe and pwsh.exe and prints what argv-echo received.
//! Used once to check assumptions before writing the crate. Not a test.

#[cfg(not(windows))]
fn main() {
    eprintln!("probe runs on Windows only");
}

#[cfg(windows)]
fn main() {
    imp::main();
}

#[cfg(windows)]
mod imp {
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    fn decode_hex(s: &str) -> String {
        if s == "-" {
            return String::new();
        }
        let units: Vec<u16> = (0..s.len())
            .step_by(4)
            .map(|i| u16::from_str_radix(&s[i..i + 4], 16).unwrap())
            .collect();
        String::from_utf16_lossy(&units)
    }

    fn show(out: &std::process::Output) {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut echoed = false;
        for l in stdout.lines() {
            let mut it = l.split(' ');
            match it.next() {
                Some("cmdline") => {
                    echoed = true;
                    let v: Vec<String> = it.map(decode_hex).collect();
                    println!("    cmdline: {:?}", v.join(" "));
                }
                Some(name @ ("std" | "shell32" | "ucrt")) => {
                    let v: Vec<String> = it.map(decode_hex).collect();
                    println!("    {name:8}: {v:?}");
                }
                _ => println!("    out: {l}"),
            }
        }
        if !echoed {
            println!("    (argv-echo did not run)");
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        for l in stderr.lines().take(12) {
            println!("    err: {l}");
        }
        println!("    exit: {:?}", out.status.code());
    }

    fn cmd(name: &str, raw: &str) {
        println!("== cmd: {name}");
        println!("    raw: cmd.exe {raw}");
        let out = Command::new("cmd.exe").raw_arg(raw).output().expect("spawn cmd");
        show(&out);
    }

    fn b64(bytes: &[u8]) -> String {
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for c in bytes.chunks(3) {
            let n = (c[0] as u32) << 16
                | (*c.get(1).unwrap_or(&0) as u32) << 8
                | *c.get(2).unwrap_or(&0) as u32;
            s.push(T[(n >> 18) as usize & 63] as char);
            s.push(T[(n >> 12) as usize & 63] as char);
            s.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
            s.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
        }
        s
    }

    fn encoded(script: &str) -> String {
        let bytes: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        b64(&bytes)
    }

    fn ps(shell: &str, name: &str, script: &str) {
        println!("== {shell}: {name}");
        println!("    script: {script}");
        let out = Command::new(shell)
            .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-EncodedCommand"])
            .arg(encoded(script))
            .output()
            .expect("spawn powershell");
        show(&out);
    }

    fn ps_command(shell: &str, name: &str, script: &str, exit: Option<&str>) {
        println!("== {shell} -Command: {name}");
        println!("    script: {script}");
        let mut c = Command::new(shell);
        c.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"]).arg(script);
        if let Some(code) = exit {
            c.env("ARGV_ECHO_EXIT", code);
        }
        let out = c.output().expect("spawn powershell");
        show(&out);
    }

    fn ps_both(name: &str, script: &str) {
        ps("powershell.exe", name, script);
        ps("pwsh.exe", name, script);
        for mode in ["Legacy", "Standard"] {
            ps(
                "pwsh.exe",
                &format!("{name} [{mode}]"),
                &format!("$PSNativeCommandArgumentPassing = '{mode}'; {script}"),
            );
        }
    }

    fn copy_echo(echo: &Path, dir: &Path) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let dst = dir.join("argv-echo.exe");
        std::fs::copy(echo, &dst).unwrap();
        dst
    }

    fn sq(s: &str) -> String {
        // PowerShell single-quoted literal, doubling all five quote characters.
        let mut o = String::from("'");
        for c in s.chars() {
            o.push(c);
            if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}') {
                o.push(c);
            }
        }
        o.push('\'');
        o
    }

    pub fn main() {
        let me = std::env::current_exe().unwrap();
        let echo = me.with_file_name("argv-echo.exe");
        let base = PathBuf::from(std::env::var("RUNNER_TEMP").unwrap_or_else(|_| ".".into()))
            .join("wqprobe");
        let plain = copy_echo(&echo, &base.join("plain"));
        let spaced = copy_echo(&echo, &base.join("a b"));
        let special = copy_echo(
            &echo,
            &base.join("wq a&b (c)^d$e@f'g`h~k;l,m=n+o#p{q}r \u{2019}\u{2018}"),
        );
        let bracket = copy_echo(&echo, &base.join("wq [x] y"));
        let pct = copy_echo(&echo, &base.join("wq %USERNAME% !OS! x"));
        let quotes = copy_echo(&echo, &base.join("wq \u{2019}\u{2018}\u{201a}\u{201b}'"));
        let p = |x: &PathBuf| x.display().to_string();

        println!("##### versions");
        ps("powershell.exe", "version", "$PSVersionTable.PSVersion.ToString()");
        ps("pwsh.exe", "version", "$PSVersionTable.PSVersion.ToString(); $PSNativeCommandArgumentPassing");
        cmd("ver", "/d /c ver");

        println!("##### cmd: the @ prefix and the /c quote rules");
        let sp = p(&special);
        let s1 = format!("@\"{sp}\" ^\"x y^\" a^&b");
        cmd("@ prefix, unwrapped /c S", &format!("/d /c {s1}"));
        cmd("@ prefix, /s /c \"S\"", &format!("/d /s /c \"{s1}\""));
        cmd("@ prefix, /c \"S\"", &format!("/d /c \"{s1}\""));
        cmd("@ prefix, /s /c S", &format!("/d /s /c {s1}"));
        let s0 = format!("\"{sp}\" ^\"x y^\" a^&b");
        cmd("no @, unwrapped /c S (expected to break)", &format!("/d /c {s0}"));
        cmd("no @, /s /c \"S\"", &format!("/d /s /c \"{s0}\""));
        let pl = p(&plain);
        cmd("@ plain path no args unwrapped", &format!("/d /c @\"{pl}\""));
        let spc = p(&spaced);
        cmd("@ spaced path no args unwrapped (rule 1 case)", &format!("/d /c @\"{spc}\""));
        cmd("@ spaced path no args wrapped", &format!("/d /c \"@\"{spc}\"\""));
        cmd("no @ spaced path no args unwrapped", &format!("/d /c \"{spc}\""));

        println!("##### cmd: caret-escaped CRT tokens");
        cmd(
            "carets",
            &format!(
                "/d /s /c \"@\"{pl}\" ^\"a b^\" ^\"a\\^\"b^\" a^&b ^\"a^&b c^\" ^^ ^(x^) ^<^>^| ^\"^\" ^\"a b\\\\^\" x\\ ^@y\""
            ),
        );
        cmd(
            "delimiters at tail start and bare",
            &format!("/d /s /c \"@\"{pl}\" =a ,b ;c d=e f,g h;i\""),
        );
        cmd("delimiter first: comma", &format!("/d /s /c \"@\"{pl}\" ,b\""));
        cmd("delimiter first: semicolon", &format!("/d /s /c \"@\"{pl}\" ;c\""));
        cmd("delimiter first: equals", &format!("/d /s /c \"@\"{pl}\" =a\""));
        cmd("spaces and tabs between args", &format!("/d /s /c \"@\"{pl}\"   a \t b\""));
        cmd("no space after program", &format!("/d /s /c \"@\"{pl}\"x\""));
        cmd("quoted builtin echo", "/d /s /c \"@\"echo\" hi\"");
        cmd("quoted builtin dir", "/d /s /c \"@\"dir\" /b\"");
        cmd("/v:on without !", &format!("/d /v:on /s /c \"@\"{pl}\" ^\"a b^\" a^&b ^^x\""));
        cmd("/e:off", &format!("/d /e:off /s /c \"@\"{pl}\" ^\"a b^\" a^&b ^^x\""));
        cmd("non-ASCII", &format!("/d /s /c \"@\"{pl}\" ^\"日本 語^\" é ＂x\""));

        println!("##### cmd: percent and exclamation (info)");
        cmd("%cd:~,% hack", &format!("/d /s /c \"@\"{pl}\" a%%cd:~,%PATH%%cd:~,%b\""));
        cmd("caret percent", &format!("/d /s /c \"@\"{pl}\" ^%PATH^% ^%NOPE^%\""));
        cmd("percent in quotes", &format!("/d /s /c \"@\"{pl}\" \"%OS%\" %OS% %NOPE%\""));
        let pc = p(&pct);
        cmd("program path with % and ! (v:off)", &format!("/d /s /c \"@\"{pc}\" x\""));
        cmd("program path with % and ! (v:on)", &format!("/d /v:on /s /c \"@\"{pc}\" x\""));
        cmd("! in arg v:on", &format!("/d /v:on /s /c \"@\"{pl}\" a!OS!b c^^!d ^\"e!f^\"\""));

        println!("##### cmd: batch file context");
        let bat = base.join("t.bat");
        std::fs::write(
            &bat,
            format!(
                "@\"{sp}\" ^\"x y^\" a^&b ^^z ^\"q\\^\"r^\" ^(p^)\r\n@\"{pl}\" ;c =d\r\n"
            ),
        )
        .unwrap();
        cmd("batch file", &format!("/d /c \"{}\"", p(&bat)));
        let bat2 = base.join("ctrlz.bat");
        std::fs::write(&bat2, format!("@\"{pl}\" ^\"a\u{1a}b^\" c\r\n")).unwrap();
        cmd("batch file with ctrl-z", &format!("/d /c \"{}\"", p(&bat2)));
        cmd("ctrl-z in /c", &format!("/d /s /c \"@\"{pl}\" ^\"a\u{1a}b^\" c\""));

        println!("##### PowerShell");
        let e = sq(&pl);
        ps_both("whitespace + trailing backslash", &format!("& {e} 'a b\\' 'c\\'"));
        ps_both("empty arg", &format!("& {e} '' x"));
        ps_both("embedded quote", &format!("& {e} 'a\"b' 'c \"d e\" f'"));
        ps_both("specials", &format!("& {e} '--%' '--' '-x.y' '-x:y z' '@x' '$x' '`x' 'a,b' 'a;b' '#c'"));
        ps_both("unicode quotes", &format!("& {e} {}", sq("a\u{2019}b\u{2018}c\u{201a}d\u{201b}e'f")));
        ps_both("nbsp and ideographic space + trailing backslash", &format!("& {e} 'a\u{a0}b\\' 'c\u{3000}d\\'"));
        ps_both("tab and newline", &format!("& {e} 'a\tb' 'c\nd'"));
        ps_both("special program path", &format!("& {} x", sq(&sp)));
        ps_both("bracket program path", &format!("& {} x", sq(&p(&bracket))));
        ps_both("percent program path", &format!("& {} x", sq(&pc)));
        ps_both("quote program path", &format!("& {} x", sq(&p(&quotes))));
        ps_both("spaced program", &format!("& {} 'a b' c", sq(&spc)));
        for shell in ["powershell.exe", "pwsh.exe"] {
            ps_command(shell, "plain -Command", &format!("& {e} 'a b' '$x' 'c'"), None);
            ps_command(shell, "exit code bare", &format!("& {e} x"), Some("3"));
            ps_command(shell, "exit code + exit", &format!("& {e} x; exit $LASTEXITCODE"), Some("3"));
        }
    }
}
