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
            .join("wqprobe2");
        let plain = copy_echo(&echo, &base.join("plain"));
        let p = |x: &PathBuf| x.display().to_string();
        let pl = p(&plain);
        let e = sq(&pl);

        println!("##### cmd: quoted builtins");
        cmd("quoted ver", "/d /s /c \"@\"ver\"\"");
        cmd("quoted vol", "/d /s /c \"@\"vol\"\"");
        cmd("quoted cd", "/d /s /c \"@\"cd\"\"");
        cmd("bare ver", "/d /s /c \"@ver\"");
        cmd("where echo", "/d /s /c \"where echo & where dir\"");

        println!("##### cmd: @ in compound commands and blocks");
        cmd("after &&", &format!("/d /s /c \"cd /d C:\\ && @\"{pl}\" ^(x^) a^&b\""));
        cmd("in block", &format!("/d /s /c \"if 1==1 (@\"{pl}\" ^(x^) a^&b)\""));
        let bat = base.join("block.bat");
        std::fs::write(
            &bat,
            format!("@echo off\r\nif 1==1 (\r\n  @\"{pl}\" ^(x^) a^&b ^\"c ^) d^\"\r\n)\r\n"),
        )
        .unwrap();
        cmd("block in batch", &format!("/d /c \"{}\"", p(&bat)));

        println!("##### PowerShell: values the native binder treats specially");
        ps_both("-x:y z alone", &format!("& {e} '-x:y z' '-a:' 'b'"));
        ps_both("--% last", &format!("& {e} 'a b' '--%'"));
        ps_both("--% then spaced", &format!("& {e} '--%' 'a b' 'c%OS%d'"));
        ps_both("near misses", &format!("& {e} '--%x' '-%' '---%' ' --%' '--% ' '—%'"));
        ps_both("dash variants", &format!("& {e} '\u{2013}\u{2013}%' '\u{2014}%' '\u{2015}\u{2015}%'"));
        ps_both("array-ish", &format!("& {e} 'a','b' 'c'"));
    }
}
