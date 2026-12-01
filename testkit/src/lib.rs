//! Test support for `winquote`. Not published.
//!
//! - [`models`]: independent re-implementations of the readers (the C runtime,
//!   cmd.exe, PowerShell), checked against what the real readers did on Windows.
//! - [`oracle`]: an independent restatement of the refusal rules.
//! - [`random`]: a seeded generator of programs and arguments.
//! - [`cases`]: known hard inputs.
//! - `win` (Windows only): runs strings through the real readers.

pub mod cases;
pub mod models;
pub mod oracle;
pub mod random;
#[cfg(windows)]
pub mod win;

/// Seeds for the random round trips: a fixed one, one from `WINQUOTE_SEED`
/// if set, and one derived from `GITHUB_SHA` if set (so each commit explores
/// new cases, and a failure is reproducible from the commit).
pub fn seeds() -> Vec<u64> {
    let mut seeds = vec![0x5eed_0001];
    if let Ok(text) = std::env::var("WINQUOTE_SEED") {
        let text = text.trim();
        let parsed = match text.strip_prefix("0x") {
            Some(hex) => u64::from_str_radix(hex, 16),
            None => text.parse(),
        };
        seeds.push(parsed.expect("WINQUOTE_SEED must be a number"));
    }
    if let Ok(sha) = std::env::var("GITHUB_SHA") {
        if let Some(prefix) = sha.get(..16) {
            if let Ok(seed) = u64::from_str_radix(prefix, 16) {
                seeds.push(seed);
            }
        }
    }
    seeds
}
