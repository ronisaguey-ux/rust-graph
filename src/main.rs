//! rust-graph: a code knowledge graph. See README.md.

mod alloc;
mod banner;
mod expr;
mod facts;
mod index;
mod json;
mod langs;
mod lexer;
mod parser;
mod pipeline;
mod resolve;
mod sha256;

use std::path::PathBuf;
use std::process::ExitCode;

use pipeline::Options;

#[global_allocator]
static POOL: alloc::Pool = alloc::Pool::new();

const USAGE: &str = "usage: rust-graph build <root> [--out DIR] [--stdout] [--cache DIR] [--no-cache]
                        [--max-files N] [--max-file-bytes N]
       rust-graph parse-file <path> [--stdin]
       rust-graph languages
       rust-graph --version";

fn number(value: Option<String>, flag: &str) -> Result<u64, String> {
    value.and_then(|text| text.parse().ok()).ok_or_else(|| format!("{flag} needs a number"))
}

fn options(args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut args = args;
    let mut root = None;
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--out" => options.out = Some(PathBuf::from(args.next().ok_or("--out needs a directory")?)),
            "--stdout" => options.stdout = true,
            "--cache" => options.cache = Some(PathBuf::from(args.next().ok_or("--cache needs a directory")?)),
            "--no-cache" => options.no_cache = true,
            "--max-files" => options.max_files = number(args.next(), "--max-files")? as usize,
            "--max-file-bytes" => options.max_file_bytes = number(args.next(), "--max-file-bytes")?,
            #[cfg(all(feature = "deep", feature = "parser"))] "--frce-report" => options.frce_report = true,
            #[cfg(all(feature = "deep", feature = "parser"))] "--frce-dump" => options.frce_dump = Some(PathBuf::from(args.next().ok_or("--frce-dump needs a file")?)),
            // The lexer is the only reader a default build has, so the flags that
            // ask for it are accepted in every build (one reader per record).
            #[cfg(not(all(feature = "deep", feature = "parser")))] "--lexer" | "--no-fallback" => {},
            #[cfg(all(feature = "deep", feature = "parser"))] "--deep" | "--lexer" | "--no-fallback" | "--compare" => { if options.path != pipeline::PathMode::Auto { return Err("choose one of --deep and --lexer, not both".to_string()); } options.path = match arg.as_str() { "--deep" => pipeline::PathMode::Deep, "--lexer" | "--no-fallback" => pipeline::PathMode::Lexer, _ => pipeline::PathMode::Compare }; },
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            path if root.is_none() => root = Some(PathBuf::from(path)),
            extra => return Err(format!("unexpected argument {extra}")),
        }
    }
    options.root = root.ok_or("build needs a root directory")?;
    Ok(options)
}

fn parse_file(args: impl Iterator<Item = String>) -> Result<(), String> {
    let mut args = args;
    let mut path = None;
    let mut stdin = false;
    while let Some(arg) = args.next() {
        if arg == "--stdin" {
            stdin = true;
        } else if arg.starts_with("--") {
            return Err(format!("unknown option {arg}"));
        } else if path.is_none() {
            path = Some(arg);
        } else {
            return Err(format!("unexpected argument {arg}"));
        }
    }
    let path = path.ok_or("parse-file needs a path")?;
    let bytes = if stdin {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut std::io::stdin(), &mut bytes).map_err(|error| error.to_string())?;
        bytes
    } else {
        std::fs::read(&path).map_err(|error| error.to_string())?
    };
    let json = pipeline::parse_file_json(&path, &bytes)?;
    println!("{json}");
    Ok(())
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let result = match args.next().as_deref() {
        Some("build") => {
            banner::print_banner();
            options(args).and_then(|options| pipeline::build(&options).map_err(|error| error.to_string()))
        }
        Some("parse-file") => parse_file(args),
        Some("languages") => {
            banner::print_banner();
            for (suffix, tag, name) in langs::all_suffixes() {
                println!(".{suffix}\t{tag}\t{name}");
            }
            Ok(())
        }
        // Three spellings, because callers guess: the pin check in a host that
        // wraps this engine tries `--version`, then `-V`, then `version`, and a
        // build that answers only the first reads as "no version" to two of the
        // three probes. Same reason `--help` exits successfully rather than
        // falling through to the usage error: a capability probe should not
        // have to treat a documented flag as a failure.
        Some("--version" | "-V" | "version") => {
            println!("rust-graph {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("--help" | "-h" | "help") => {
            println!("{USAGE}");
            #[cfg(all(feature = "deep", feature = "parser"))]
            println!("{USAGE_DEEP}");
            Ok(())
        }
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("rust-graph: {message}"); #[cfg(all(feature = "deep", feature = "parser"))] if message.starts_with("usage:") { eprintln!("{USAGE_DEEP}"); }
            ExitCode::from(2)
        }
    }
}

// ---------------------------------------------------------------------------
// The second parser: features `deep` and `parser`.
//
// Declared after the last line the default build already had, for the same
// reason as the pipeline's own section: a debug build's line table encodes
// line numbers, so a declaration placed above would move bytes the default
// binary is measured by. With the features off nothing here exists.
// ---------------------------------------------------------------------------

#[cfg(all(feature = "deep", feature = "parser"))] mod deep;

/// Gives the crate root the name `crate::deep_integration`, which
/// `src/deep_facts.rs` imports. It is a glob of a one-name module so this file
/// never writes the bridge's name; `crates/deep-bench` checks that the default
/// build does not carry the bridge at all.
#[cfg(all(feature = "deep", feature = "parser"))]
use crate::pipeline::gate::*;

#[cfg(all(feature = "deep", feature = "parser"))]
const USAGE_DEEP: &str = "       --deep          the parser only: read every file through the CST, ignore the lexer
       --lexer         the lexer only: one pass, no fallback  (alias: --no-fallback)
       --compare       parse both ways, print the per-file difference and exit without choosing
       --frce-report   after the run, print the FRCE table: every fallback classified, ranked by LOC
       --frce-dump F   after the run, write one JSON object per kept fallback sample to F
       (default: the lexer, with the parser as fallback — the CST is used when it is the
        heavier record, and when the lexer found nothing at all)";
