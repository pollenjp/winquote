//! Prints the arguments this process received, as seen by three parsers.
//!
//! Output (one line each, UTF-16 code units as 4-digit hex, `-` for an empty
//! string, fields separated by a single space):
//!
//! ```text
//! cmdline <hex>
//! std <hex> <hex> ...
//! shell32 <hex> <hex> ...
//! ucrt <hex> <hex> ...
//! ```
//!
//! `std` is Rust's own parser, `shell32` is `CommandLineToArgvW`, `ucrt` is the
//! Universal CRT's `parse_command_line` (what a C program's `wmain` receives).
//! Every list starts with argv\[0\].
//!
//! If the environment variable `ARGV_ECHO_TAG` is set, a line `tag <hex>` with
//! its value comes first, so that a test can match reports to cases. If
//! `ARGV_ECHO_EXIT` holds a number, the process exits with that code after
//! printing.

use std::io::Write;

fn hex(units: &[u16]) -> String {
    if units.is_empty() {
        return "-".to_owned();
    }
    let mut out = String::with_capacity(units.len() * 4);
    for u in units {
        out.push_str(&format!("{u:04x}"));
    }
    out
}

fn line(name: &str, args: &[Vec<u16>]) -> String {
    let mut out = name.to_owned();
    for a in args {
        out.push(' ');
        out.push_str(&hex(a));
    }
    out
}

#[cfg(windows)]
mod win {
    use core::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn GetCommandLineW() -> *const u16;
        pub fn LocalFree(mem: *mut c_void) -> *mut c_void;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        pub fn CommandLineToArgvW(cmdline: *const u16, argc: *mut i32) -> *mut *mut u16;
    }

    #[link(name = "ucrt")]
    unsafe extern "C" {
        pub fn _configure_wide_argv(mode: i32) -> i32;
        pub fn __p___argc() -> *mut i32;
        pub fn __p___wargv() -> *mut *mut *mut u16;
    }

    /// Reads a NUL-terminated UTF-16 string.
    ///
    /// # Safety
    /// `p` must point to a NUL-terminated UTF-16 string.
    pub unsafe fn wide(p: *const u16) -> Vec<u16> {
        let mut len = 0;
        // SAFETY: the caller guarantees a terminating NUL.
        unsafe {
            while *p.add(len) != 0 {
                len += 1;
            }
            std::slice::from_raw_parts(p, len).to_vec()
        }
    }

    pub fn command_line() -> Vec<u16> {
        // SAFETY: GetCommandLineW returns a pointer to a NUL-terminated string
        // owned by the process.
        unsafe { wide(GetCommandLineW()) }
    }

    pub fn shell32() -> Vec<Vec<u16>> {
        let mut argc = 0;
        // SAFETY: GetCommandLineW is valid; CommandLineToArgvW returns an array
        // of argc NUL-terminated strings, freed with LocalFree.
        unsafe {
            let argv = CommandLineToArgvW(GetCommandLineW(), &mut argc);
            assert!(!argv.is_null(), "CommandLineToArgvW failed");
            let out = (0..argc as usize).map(|i| wide(*argv.add(i))).collect();
            LocalFree(argv.cast());
            out
        }
    }

    pub fn ucrt() -> Vec<Vec<u16>> {
        // 1 = _crt_argv_unexpanded_arguments
        // SAFETY: _configure_wide_argv fills __argc and __wargv from
        // GetCommandLineW; afterwards __wargv holds __argc NUL-terminated strings.
        unsafe {
            let rc = _configure_wide_argv(1);
            assert_eq!(rc, 0, "_configure_wide_argv failed");
            let argc = *__p___argc();
            let argv = *__p___wargv();
            (0..argc as usize).map(|i| wide(*argv.add(i))).collect()
        }
    }
}

fn main() {
    let std_args: Vec<Vec<u16>> = std::env::args_os()
        .map(|a| {
            #[cfg(windows)]
            {
                use std::os::windows::ffi::OsStrExt;
                a.encode_wide().collect()
            }
            #[cfg(not(windows))]
            {
                a.to_string_lossy().encode_utf16().collect()
            }
        })
        .collect();

    let mut out = String::new();
    if let Some(tag) = std::env::var_os("ARGV_ECHO_TAG") {
        let units: Vec<u16> = tag.to_string_lossy().encode_utf16().collect();
        out.push_str(&format!("tag {}\n", hex(&units)));
    }
    #[cfg(windows)]
    {
        out.push_str(&format!("cmdline {}\n", hex(&win::command_line())));
        out.push_str(&line("std", &std_args));
        out.push('\n');
        out.push_str(&line("shell32", &win::shell32()));
        out.push('\n');
        out.push_str(&line("ucrt", &win::ucrt()));
        out.push('\n');
    }
    #[cfg(not(windows))]
    {
        out.push_str(&line("std", &std_args));
        out.push('\n');
    }

    let mut stdout = std::io::stdout().lock();
    stdout.write_all(out.as_bytes()).expect("write stdout");
    stdout.flush().expect("flush stdout");

    if let Ok(code) = std::env::var("ARGV_ECHO_EXIT") {
        if let Ok(code) = code.trim().parse::<i32>() {
            std::process::exit(code);
        }
    }
}
