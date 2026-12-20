//! Elixir behaviours: a callback the runtime invokes is a root reference.
//!
//! `@impl` marks a callback, `@behaviour` and `use` make a callback contract
//! live, and `defoverridable`/`super` reference the overridden callback. The
//! reference is filed on the annotation line, so it is a root edge and not the
//! self-call a `def` line writes. Arity must match: an `@impl true` on the
//! wrong shape marks nothing, and a plain `def` with no behaviour stays plain.

#![cfg(all(feature = "deep", feature = "parser"))]

#[path = "../src/facts.rs"]
mod facts;
#[path = "../src/json.rs"]
mod json;
#[path = "../src/langs.rs"]
mod langs;
#[path = "../src/lexer.rs"]
mod lexer;
#[path = "../src/expr.rs"]
mod expr;
#[path = "../src/parser.rs"]
mod parser;
#[path = "../src/deep/mod.rs"]
mod deep;
#[path = "../src/deep_integration.rs"]
mod deep_integration;
#[path = "../src/deep_facts/mod.rs"]
mod deep_facts;

use std::collections::BTreeSet;

use deep_integration::Lang;

fn record(source: &str) -> facts::Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Elixir).expect("an Elixir tree");
    deep_facts::extract(source.as_bytes(), &cst, Lang::Elixir)
}

/// The references filed on the module symbol, as (path, line).
fn module_refs(facts: &facts::Facts) -> BTreeSet<(String, u32)> {
    facts
        .symbols
        .iter()
        .find(|symbol| symbol.name.is_empty())
        .map(|module| module.calls.iter().map(|call| (call.path.clone(), call.line)).collect())
        .unwrap_or_default()
}

#[test]
fn an_impl_callback_is_a_root_and_a_wrong_arity_is_not() {
    let facts = record(
        "defmodule Server do\n  @behaviour GenServer\n  @impl true\n  def init(arg), do: arg\n  def handle_call(a, b, c), do: a\n  @impl true\n  def handle_call(a, b), do: a\n  def handle_foo(x), do: x\nend\n",
    );
    let refs = module_refs(&facts);
    for (path, line) in [
        ("GenServer", 2),
        ("init", 2),
        ("handle_call", 2),
        ("init", 3),
    ] {
        assert!(refs.contains(&(path.to_string(), line)), "{path}@{line} missing: {refs:?}");
    }
    // handle_call/2 is not a GenServer callback, so its @impl marks nothing.
    assert!(!refs.contains(&("handle_call".to_string(), 6)), "a wrong arity was marked: {refs:?}");
    // A plain def is only the self-call on its own line, never a root.
    assert!(!refs.iter().any(|(path, line)| path == "handle_foo" && *line != 8), "a plain def became a root: {refs:?}");
}

#[test]
fn a_live_view_use_marks_its_callbacks() {
    let facts = record(
        "defmodule Page do\n  use Phoenix.LiveView\n  def mount(_p, _s, socket), do: socket\n  def handle_event(_e, _p, socket), do: socket\n  def render(assigns), do: assigns\nend\n",
    );
    let refs = module_refs(&facts);
    for (path, line) in [
        ("Phoenix.LiveView", 2),
        ("mount", 2),
        ("handle_event", 2),
        ("render", 2),
    ] {
        assert!(refs.contains(&(path.to_string(), line)), "{path}@{line} missing: {refs:?}");
    }
}

#[test]
fn an_impl_without_a_behaviour_reads_the_standard_contract() {
    let facts = record("defmodule Alone do\n  @impl true\n  def init(x), do: x\nend\n");
    assert!(module_refs(&facts).contains(&("init".to_string(), 2)), "{:?}", module_refs(&facts));
}

#[test]
fn overridable_and_super_reference_the_callback() {
    let facts = record("defmodule Over do\n  def child_spec(x), do: super(x)\n  defoverridable child_spec: 1\nend\n");
    let refs = module_refs(&facts);
    assert!(refs.contains(&("child_spec".to_string(), 2)), "super did not reference child_spec: {refs:?}");
    assert!(refs.contains(&("child_spec".to_string(), 3)), "defoverridable did not reference child_spec: {refs:?}");
}
