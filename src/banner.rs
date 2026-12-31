//! The startup banner: the rust-graph mark drawn in copper half blocks.
//!
//! Colour is applied only when stdout is a terminal and `NO_COLOR` is unset,
//! so piped output stays clean (valid JSON on `build --stdout`, greppable
//! `languages`). The mark is the same circuit-tree as `assets/logo.svg`,
//! rasterised to a 38x20 cell grid so the binary carries no image decoder.

use std::io::{IsTerminal, Write};

const MARK: &[&str] = &[
    "              ▄   ██   ▄",
    "           ▄  █▀▄    ▄▀█  ▄",
    "       █▄  █ █   ▀██▀   █ █  ▄▄",
    "     ▄   ▀▀██  █ ▄██▄ █  ██▀▀   ▄",
    "     ▀▄ █▄  ▀▄  █▀  ▀█  ▄▀  ▄█ ▄▀",
    "  ▀▀▀ █   █   ██  ▄▄  ██   █   █ ▀▀▀",
    " ▄▄▄▄▄██▄▄█▄  ██ █  ▄▄██  ▄█▄▄██▄▄▄▄▄",
    " ▀█▄  ▄   ▀██▄██  ██  ██▄██▀  ▄▄  ▄█▀",
    "▄▄ ▀█  ▀▄  █  ▀██▄▄ ▄██▀  █  ▄▀  █▀ ▄▄",
    "▀▀▀▀██▄ ▀  ▀█   ▀████▀   █▀  ▀ ▄██▀▀▀▀",
    " ▄▄▀▀  ▀▄▄▄▄██▄  ████  ▄██▄▄▄▄▀  ▀▀▄▄",
    " ▀▀  ▀▄ ▄▀▀▀▀ ██████████ ▀▀▀▀▄ ▄▀  ▀▀",
    "   ▀█ ▀█▀       ▀███▀        ▀█▀ ▀▀",
    "                 ███▄",
    "                ▄████",
    "                ██████",
    "          ▄▄▄▄▀▀ █ ▀█ ▀▀▄▄▄▄",
    "        █▀  █  ▄█▀  ▀█▄  █  ▀█",
    "           █▀▀█▄ ▀▄▄█ ▄█▀▀█",
    "              ▀▀  ██  ▀▀",
];

const WORDMARK: &str = "R U S T - G R A P H";

fn copper(row: usize, rows: usize) -> (u8, u8, u8) {
    // Top #f0a66a to bottom #9a5326, matching the SVG gradient.
    let t = if rows <= 1 { 0.0 } else { row as f32 / (rows - 1) as f32 };
    let mix = |a: f32, b: f32| (a + (b - a) * t).round() as u8;
    (mix(240.0, 154.0), mix(166.0, 83.0), mix(106.0, 38.0))
}

/// Render the banner as a string; `colour` picks truecolor ANSI or plain text.
pub fn banner_text(colour: bool) -> String {
    let rows = MARK.len();
    let mut out = String::new();
    for (row, line) in MARK.iter().enumerate() {
        if colour {
            let (r, g, b) = copper(row, rows);
            out.push_str(&format!("\x1b[38;2;{r};{g};{b}m{line}\x1b[0m"));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    let tagline = format!("a code knowledge graph · v{}", env!("CARGO_PKG_VERSION"));
    let width = MARK.iter().map(|l| l.chars().count()).max().unwrap_or(38);
    let indent = " ".repeat(width.saturating_sub(WORDMARK.len().max(tagline.chars().count())) / 2);
    if colour {
        out.push_str(&format!("{indent}\x1b[1m{WORDMARK}\x1b[0m\n"));
        out.push_str(&format!("{indent}\x1b[2m{tagline}\x1b[0m\n"));
    } else {
        out.push_str(&format!("{indent}{WORDMARK}\n"));
        out.push_str(&format!("{indent}{tagline}\n"));
    }
    out
}

/// Print the banner when stdout is a terminal and `NO_COLOR` is unset.
pub fn print_banner() {
    let colour = std::io::stdout().is_terminal()
        && std::env::var_os("NO_COLOR").is_none()
        && std::env::var("TERM").map(|t| t != "dumb").unwrap_or(true);
    let _ = std::io::stdout().write_all(banner_text(colour).as_bytes());
}
