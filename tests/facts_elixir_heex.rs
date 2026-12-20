//! HEEx templates: expressions and component tags are references.
//!
//! A `~H"""..."""` body (or a .heex file) is markup around Elixir code:
//! `<%= f(@x) %>`, `{@handler}` in an attribute value and `<.component>`
//! name things the owning module can define or import. Plain text and a plain
//! HTML attribute are not code, and a name that resolves to nothing stays
//! unresolved.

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
#[path = "../src/index.rs"]
mod index;
#[path = "../src/resolve.rs"]
mod resolve;
#[path = "../src/sha256.rs"]
mod sha256;
#[path = "../src/deep/mod.rs"]
mod deep;
#[path = "../src/deep_integration.rs"]
mod deep_integration;
#[path = "../src/deep_facts/mod.rs"]
mod deep_facts;

use std::rc::Rc;

use deep_integration::Lang;

fn record(source: &str) -> facts::Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Elixir).expect("an Elixir tree");
    deep_facts::extract(source.as_bytes(), &cst, Lang::Elixir)
}

struct FileImports(Vec<Vec<facts::Import>>);

impl resolve::ImportSource for FileImports {
    fn imports_of(&mut self, file: u32) -> Rc<Vec<facts::Import>> {
        Rc::new(self.0.get(file as usize).cloned().unwrap_or_default())
    }

    fn bases_of(&mut self, _file: u32, _class: &str) -> Vec<String> {
        Vec::new()
    }
}

const PAGE: &str = r#"defmodule Page do
  alias MyApp.Components, as: MyComponents
  def f(x), do: x
  def handler(x), do: x
  def component(assigns), do: assigns
  def render(assigns) do
    ~H"""
    <%= f(@x) %>
    <div phx-click={@handler}>
      <.component item={@item} />
      <MyComponents.card />
      just text not_a_ref(@nope)
      <div class="also_not_a_ref"></div>
      {unknown_name}
    </div>
    """
  end
end
"#;

const COMPONENTS: &str = "defmodule Components do
  def card(assigns), do: assigns
end
";

#[test]
fn a_heex_template_references_what_it_names() {
    let page = record(PAGE);
    let components = record(COMPONENTS);
    let mut index = index::Index::default();
    index.add_file("page.ex", &page);
    index.add_file("MyApp/Components.ex", &components);
    index.seal();
    let mut imports = FileImports(vec![page.imports.clone(), components.imports.clone()]);
    let mut resolver = resolve::Resolver::new(&index, &mut imports);
    let mut bound: Vec<(String, String)> = Vec::new();
    for symbol in &page.symbols {
        for (position, call) in symbol.calls.iter().enumerate() {
            if let resolve::Outcome::Bound(found) =
                resolver.call_at(&call.path, symbol, position, 0, &page, resolve::Scope::default())
            {
                bound.push((call.path.clone(), index.id(&found.row)));
            }
        }
    }
    for (path, id) in [
        ("f", ":f"),
        ("handler", ":handler"),
        ("component", ":component"),
        ("MyComponents.card", ":card"),
    ] {
        assert!(
            bound.iter().any(|(bound_path, bound_id)| bound_path == path && bound_id.ends_with(id)),
            "{path} did not bind: {bound:?}"
        );
    }
    // Text and a plain HTML attribute produce no edge. The general Elixir
    // scanner may still spell a word it sees, but nothing binds it.
    for name in ["not_a_ref", "also_not_a_ref"] {
        assert!(!bound.iter().any(|(path, _)| path == name), "{name} from markup bound: {bound:?}");
    }
    // An unknown name is extracted from `{...}` but has no declaration to
    // bind to.
    assert!(page.symbols.iter().flat_map(|symbol| symbol.calls.iter()).any(|call| call.path == "unknown_name"));
    assert!(!bound.iter().any(|(path, _)| path == "unknown_name"), "an unknown name was guessed: {bound:?}");
}

#[test]
fn an_eex_tag_is_code_and_its_text_is_not() {
    let source = "<%= link \"x\", to: path %>\n<%# hidden_comment %>\n<%= \"hello #{name} world\" %>\n<% assign(conn, :x, value) %>\ntext <%= not actually\n";
    let facts = record(source);
    let calls: Vec<(&str, u32)> =
        facts.symbols.iter().flat_map(|symbol| symbol.calls.iter().map(|call| (call.path.as_str(), call.line))).collect();
    for (path, line) in [("link", 1), ("path", 1), ("name", 3), ("assign", 4), ("conn", 4), ("value", 4)] {
        assert!(calls.contains(&(path, line)), "{path}@{line} missing: {calls:?}");
    }
    // A keyword key, a comment, the words around an interpolation and an
    // unclosed tag are not references.
    for (path, line) in [("to", 1), ("hidden_comment", 2), ("hello", 3), ("world", 3), ("not", 5), ("actually", 5)] {
        assert!(!calls.contains(&(path, line)), "{path}@{line} was read: {calls:?}");
    }
}

#[test]
fn a_heex_file_is_a_template_without_a_heredoc() {
    let source = "<div>\n  <%= show(@item) %>\n  <span class=\"plain\">text</span>\n</div>\n";
    let facts = record(source);
    let calls: Vec<&str> = facts.symbols.iter().flat_map(|symbol| symbol.calls.iter().map(|call| call.path.as_str())).collect();
    assert!(calls.contains(&"show"), "{calls:?}");
    assert!(!calls.contains(&"plain"), "{calls:?}");
}
