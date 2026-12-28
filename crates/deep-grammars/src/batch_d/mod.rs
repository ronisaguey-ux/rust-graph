//! The long tail: structural and legacy languages of the deep scan.
//!
//! One module per language, each with a `grammar!`, a hand-written step lexer
//! and fixtures under `fixtures/longtail/<language>/`. The module comments name
//! what each grammar models and what it cannot.

pub mod lex;

pub mod json;
pub mod shell;
pub mod solidity;
pub mod solidity_scan;
pub mod solidity_tokens;
pub mod sql;
pub mod tcl;
pub mod awk;
pub mod awk_scan;
pub mod awk_tokens;
pub mod clojure;
pub mod css;
pub mod elixir;
pub mod erlang;
pub mod erlang_tokens;
pub mod html;
pub mod julia;
pub mod julia_operators;
pub mod julia_scan;
pub mod julia_tokens;
pub mod lua;
pub mod lua_scan;
pub mod lua_tokens;
pub mod perl;
pub mod perl_scan;
pub mod perl_tokens;
pub mod r;
pub mod r_tokens;
pub mod yaml;
pub mod zig;
pub mod zig_scan;
