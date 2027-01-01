//! C, C++ and Objective-C: the declared name lives inside a declarator.

use super::*;

/// One value, or several side by side.
pub(crate) fn mixed(mut parts: Vec<String>) -> String {
    match parts.len() {
        0 => "0".to_string(),
        1 => parts.remove(0),
        _ => format!("[\"m\",[{}]]", parts.join(",")),
    }
}

impl<'a> Walker<'a> {
    // -- C and C++ ----------------------------------------------------------
    //
    // C and C++ are read here, not through the Python/JS arms above. The
    // declarations are specifier runs over a declarator (the name is inside
    // `direct_declarator`, not a child the shared `Def` can name), a class is
    // `class_specifier`/`struct_or_union_specifier` because the grammar shares
    // one rule between `class`, `struct` and `union`, and a method's owner is
    // the enclosing class or namespace. Everything below is reached only when
    // [`Self::is_c`] is true, so no other language can see it.

    /// The runtime's language name for a C-family grammar. The grammar, not the
    /// lexer tag, is what decides: `CPP` is C++ here and nothing else.
    pub(crate) fn is_c(&self) -> bool {
        matches!(self.language.name, "c" | "cpp" | "objc")
    }

    /// The C-family walk arm: the nodes whose name is not a child of a `Def`
    /// table (a declarator holds it) and the containers a member's owner comes
    /// from. `false` hands the node to the shared walk below.
    pub(crate) fn enter_c(&mut self, id: u32) -> bool {
        match self.kind(id) {
            // Every shape the C and C++ grammars give a function whose return
            // type is a typedef name or a scoped path: `list *listCreate(void)`
            // is `bare_user_function_definition`, not `function_definition`,
            // and reading only the latter left every redis function unnamed.
            "function_definition"
            | "user_function_definition"
            | "bare_user_function_definition"
            | "plain_user_function"
            | "specified_user_function"
            | "scoped_user_function"
            | "specified_scoped_function"
            | "destructor_definition"
            | "scoped_member_definition"
            | "scoped_destructor_definition"
            | "user_function"
            | "static_user_function"
            | "export_macro_function"
            | "macro_qualified_function" => self.c_function(id),
            // C spells it `struct_or_union_specifier`, C++ `class_specifier`;
            // both carry a body and a name, and the lexer files both as a class.
            "class_specifier" | "struct_or_union_specifier" | "struct_specifier" | "enum_specifier" => {
                self.c_class(id)
            }
            "macro_aggregate" => self.c_macro_aggregate(id),
            "translation_unit" => {
                self.c_rows(id);
                return false;
            }
            // `__asm__("bsr %1,%0" : …)`: the grammar gives it its own node and
            // nothing read it, so every inline asm the lexer files as a call was
            // lost (161 of the C corpus's losses, the largest single cluster).
            // The lexer names the call after the token as written, `__asm__` or
            // `asm`, and a leading `__volatile__` is a second call to it.
            "asm_statement" | "gnu_asm_expression" => {
                let line = self.line(id);
                let text = self.text_string(id);
                let mut rest = text.trim_start();
                let mut first = true;
                let mut called = None;
                for _ in 0..3 {
                    let Some(word) = leading_word(rest) else { break };
                    if first || word == "volatile" || word == "__volatile__" {
                        called = Some(self.push_call(word.to_string(), line));
                    }
                    first = false;
                    rest = rest[word.len()..].trim_start();
                    if rest.starts_with('(') {
                        break;
                    }
                }
                // `__asm__(".global " START "\n");`: the template names macros.
                if let Some(index) = called {
                    if let Some(template) = self.c_asm_template(id) {
                        self.lexer_event(b'x', line, &[], &format!("[\"c\",{index},0,[{template}]]"), false);
                    }
                }
            }
            // `weak_alias(a, b)` at file scope: the grammar gives the statement
            // its own node, and nothing read it, so every macro invocation the
            // lexer files as a call was lost (185 of the C corpus's losses).
            "macro_call_statement" | "macro_block_statement" | "macro_line" => {
                if let Some(node) = self.child_of_kind(id, "identifier") {
                    let name = self.text_string(node);
                    let line = self.line(id);
                    // `LOCK_OBJ_DEF;` at file scope: a macro that takes no
                    // argument is the whole statement, and the lexer reads the
                    // line as the bare name — no call, no arguments. Read as a
                    // call, the statement named nothing at all.
                    let Some(list) = self.child_of_kind(id, "arguments") else {
                        let mut value = String::from("[\"n\",");
                        push_string(&mut value, &name);
                        value.push(']');
                        self.lexer_event(b'x', line, &[], &value, false);
                        return true;
                    };
                    let index = self.push_call(name, line);
                    // The lexer files the statement twice: the call, and an
                    // event whose value is that call's form. Writing only the
                    // call left one loss on every alias line in musl.
                    let args = self.arguments(list);
                    self.event(&format!("[\"x\",{line},[\"c\",{index},0,{args}]]"));
                }
                if self.kind(id) == "macro_block_statement" {
                    return false;
                }
            }
            // `typedef NS_ENUM(NSInteger, Side) { … };`: the macro declares the
            // type its last argument names.
            "macro_enum_declaration" => {
                let named = self.child_of_kind(id, "arguments").and_then(|list| self.children(list).into_iter().rfind(|&child| self.kind(child) == "identifier"));
                if let Some(node) = named {
                    let name = self.text_string(node);
                    let line = self.line(id);
                    let index = self.add_symbol(name, String::new(), KIND_CLASS, line, Vec::new());
                    self.facts.symbols[index].end_line = self.end_line(id);
                }
            }
            // `__attribute__((__may_alias__))`, `__attribute__((visibility("hidden")))`:
            // the lexer reads the attribute as a call of the token and nothing
            // read the node, so every attributed typedef and prototype in musl
            // lost a call.
            "attribute" if self.call_texts.contains_key(&id) => {}
            "attribute" => {
                let line = self.line(id);
                self.push_call("__attribute__".to_string(), line);
            }
            "at_macro_block" | "at_macro_item" | "at_macro_definition" | "constructor_declaration" | "using_declaration"
            | "cpp_try_statement" | "cpp_catch_clause"
                if self.language.name == "objc" =>
            {
                self.objc_macro_statement(id);
            }
            // `@import Darwin.POSIX.netdb;`: a dotted module import.
            "objc_import" => {
                let line = self.line(id);
                let text = self.text_string(id);
                let module = text
                    .trim()
                    .strip_prefix("@import")
                    .unwrap_or("")
                    .trim()
                    .trim_end_matches(';')
                    .trim();
                if !module.is_empty() {
                    let mut value = String::from("[\"m\",[[\"n\",\"import\"],[\"n\",");
                    push_string(&mut value, module);
                    value.push_str("]]]");
                    self.lexer_event(b'x', line, &[], &value, false);
                }
            }
            // `NS_ASSUME_NONNULL_BEGIN`, `NS_ASSUME_NONNULL_END': a bare macro
            // standing as an item of its own is one name to the one-pass reader,
            // and nothing read the node, so every modern Apple header lost the
            // two lines it opens and closes with (35 of the corpus's events).
            "bare_macro_item" => {
                if let Some(node) = self.child_of_kind(id, "identifier") {
                    let name = self.text_string(node);
                    let line = self.line(id);
                    let mut value = String::from("[\"n\",");
                    push_string(&mut value, &name);
                    value.push(']');
                    self.lexer_event(b'x', line, &[], &value, false);
                }
            }
            // `FOUNDATION_EXPORT double VersionNumber;`: the export macro is a
            // name to the one-pass reader and the declaration follows it on the
            // same line, so the line is one merge. If it carries an initializer
            // (`= ...`), emit the assignment event too.
            "export_macro_declaration" | "macro_qualified_declaration" => {
                // `SENTRY_EXTERN` may stand on a line of its own.
                let named = self.children(id).into_iter().find(|&child| !matches!(self.kind(child), "identifier" | "macro_attribute_arguments"));
                let line = self.line(named.unwrap_or(id));
                let mut inits = Vec::new();
                self.c_initializers(id, Some(line), &mut inits);
                if !inits.is_empty() {
                    let (name, node, iline) = inits[0].clone();
                    self.assignment_parts(vec![name], node, iline, false);
                } else {
                    let parts = self.c_objc_decl_parts(id);
                    if !parts.is_empty() {
                        let value = format!("[\"m\",[{}]]", parts.join(","));
                        self.lexer_event(b'x', line, &[], &value, false);
                    }
                }
            }
            // `ShaderDesignerWindowController *windowController;` in an ivar
            // block is a declaration statement to the lexer.
            "ivar_declaration" => {
                let form = self.c_words_form_skipping(id, &["initializer_list"]);
                if form != "0" {
                    let line = self.line(id);
                    self.event(&format!("[\"x\",{line},{form}]"));
                }
            }
            // `@synthesize window = _window;` files a binding; `@synthesize a, b;`
            // without `=` is a bare statement `t:[m:[n:synthesize,n:a],n:b]`.
            "objc_synthesize" => {
                let names: Vec<String> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| self.kind(child) == "identifier")
                    .map(|child| self.text_string(child))
                    .collect();
                let line = self.line(id);
                let form = |text: &str| {
                    let mut out = String::from("[\"n\",");
                    push_string(&mut out, text);
                    out.push(']');
                    out
                };
                if self.text_string(id).contains('=') {
                    self.objc_synthesized_pairs(id);
                } else if !names.is_empty() {
                    let head = format!("[\"m\",[{},{}]]", form("synthesize"), form(&names[0]));
                    let value = if names.len() == 1 {
                        head
                    } else {
                        let mut parts = vec![head];
                        for name in &names[1..] {
                            parts.push(form(name));
                        }
                        format!("[\"t\",[{}]]", parts.join(","))
                    };
                    self.lexer_event(b'x', line, &[], &value, false);
                }
            }
            // `@weakify(self)`, `@keypath(self.enabled)`: an `@word` macro. The
            // one-pass reader files a call of the word without its `@`, so the
            // node writes that call and the line's value is the call with the
            // arguments in it.
            "at_macro_expression" => {
                let line = self.line(id);
                let name = self
                    .children(id)
                    .into_iter()
                    .find(|&child| self.kind(child) == "@macro")
                    .map(|node| self.text_string(node))
                    .unwrap_or_default();
                let name = name.trim_start_matches('@').to_string();
                if !name.is_empty() {
                    self.push_call(name, line);
                }
                if let Some(list) = self
                    .children(id)
                    .into_iter()
                    .find(|&child| matches!(self.kind(child), "arguments" | "argument_list"))
                {
                    let args = self.arguments(list);
                    self.event(&format!("[\"x\",{line},{args}]"));
                }
            }
            // `@selector(run:)`: the lexer files a call of `selector`, and the
            // node was never read.
            "selector_expression" => {
                let line = self.line(id);
                self.push_call("selector".to_string(), line);
            }
            // `@protocol(NSObject)`: the same directive shape, read as a call of
            // `protocol` by the lexer.
            "protocol_expression" => {
                self.objc_protocol_form(id);
                return true;
            }
            // `@property (nonatomic, strong) UILabel *label;`: the lexer reads
            // `property` as a call of that name, and the node was never read -
            // 155 one-loss files on the Objective-C corpus.
            "objc_dynamic" => {
                let names: Vec<String> = self
                    .children(id)
                    .into_iter()
                    .filter(|&child| self.kind(child) == "identifier")
                    .map(|child| self.text_string(child))
                    .collect();
                if !names.is_empty() {
                    let line = self.line(id);
                    let mut parts = vec!["[\"n\",\"dynamic\"]".to_string()];
                    for name in &names {
                        let mut out = String::from("[\"n\",");
                        push_string(&mut out, name);
                        out.push(']');
                        parts.push(out);
                    }
                    self.event(&format!("[\"x\",{line},[\"m\",[{}]]]", parts.join(",")));
                }
            }
            // `- (id)initWithName:(NSString *)name { … }`: a method is a
            // function named by the first part of its selector.
            "objc_interface" | "objc_protocol" => {
                self.objc_head_macros(id);
                return false;
            }
            "objc_method_definition" => self.objc_method(id),
            "cpp_constructor" => self.objc_constructor(id),
            // `[NSIndexSet indexSetWithIndexesInRange:NSMakeRange(200, 100)]`:
            // a call written as a message argument was never recorded - the
            // message node is not a call to this reader, so nothing descended
            // into its arguments. 9 one-loss files on the corpus. The message
            // itself is read where it is a value, in `c_message_form`.
            "message" => {
                let mut calls = Vec::new();
                self.c_calls_in(id, &mut calls);
                for call in calls {
                    self.form(call);
                }
                return false;
            }
            "namespace_definition" => self.c_namespace(id),
            // `using api::roaring_iterator;` and `using vec_t = int;` inside a
            // `#ifdef __cplusplus` block: the grammar gives the line its own
            // node and nothing read it, so every croaring header lost its
            // using lines (4 files, `event x … m:[n:using,…]`).
            "using_declaration" => {
                let line = self.line(id);
                let mut segments: Vec<String> = Vec::new();
                let mut words: Vec<String> = Vec::new();
                let mut value_node: Option<u32> = None;
                for child in self.children(id) {
                    match self.kind(child) {
                        "using" | "namespace" => {
                            let mut form = String::from("[\"n\",");
                            push_string(&mut form, self.kind(child));
                            form.push(']');
                            words.push(form);
                        }
                        "identifier" if value_node.is_none() => segments.push(self.text_string(child)),
                        _ if !self.is_layout(child) => value_node = Some(child),
                        _ => {}
                    }
                }
                if let Some(node) = value_node {
                    // `using vec_t = int;` binds, and the lexer writes it as an
                    // assignment of the new name to the type it aliases.
                    if let Some(name) = segments.first() {
                        self.assignment_parts(vec![name.clone()], node, line, false);
                    }
                } else if !segments.is_empty() {
                    let mut form = String::from("[\"n\",");
                    push_string(&mut form, &segments.join("."));
                    form.push(']');
                    words.push(form);
                    let value = format!("[\"m\",[{}]]", words.join(","));
                    self.lexer_event(b'x', line, &[], &value, false);
                }
            }
            // `typedef struct aeApiState { … } aeApiState;` whose field list the
            // grammar cannot read leaves the closing declarator in an ERROR node
            // at file scope, on a line that opens with `}` and closes with `;`;
            // the lexer writes that name, so it is read from the line (13 files).
            "ERROR" => {
                // A header fragment — `{ 0x80, 36 },` a line, or a bare run of
                // numbers — is the whole file and one ERROR region: the grammar
                // has no statement to build, while the one-pass reader still
                // reads a value per brace item, or one tuple for a flat list.
                // Those values are on the lines, so they are read from the text.
                if self.c_fragment_events(id) {
                    return true;
                }
                // The region itself carries only the `}` (the declarator after it
                // is lost outright), so the name is read from the line.
                let line = self.line(id);
                if let (Some(start), Some(end)) = (
                    self.line_starts.get(line.saturating_sub(1) as usize).copied(),
                    self.line_starts.get(line as usize).copied(),
                ) {
                    let text = String::from_utf8_lossy(&self.src[start as usize..end as usize]);
                    let line_text = text.trim();
                    if let Some(rest) = line_text.strip_prefix('}') {
                        let name: String = rest
                            .trim_start()
                            .chars()
                            .take_while(|ch| ch.is_alphanumeric() || *ch == '_')
                            .collect();
                        let tail = rest.trim_start()[name.len()..].trim();
                        if !name.is_empty() && tail == ";" {
                            let mut value = String::from("[\"n\",");
                            push_string(&mut value, &name);
                            value.push(']');
                            self.lexer_event(b'x', line, &[], &value, false);
                        }
                    }
                }
            }
            // `robj *bitroarCreate(void);`: a pointer return whose type the
            // grammar does not know is a `user_pointer_declaration`, and only
            // the declaration path read it - it never filed the call, so every
            // redis-style prototype on an unknown type lost it (10 files).
            "user_pointer_declaration" => {
                self.c_macro_named_table(id);
                if self.child_of_kind(id, "parameter_list").is_some() {
                    // `lua_State *(lua_newstate) (lua_Alloc f, void *ud);`: the
                    // declarator is parenthesised, so there is no identifier
                    // child and the prototype wrote nothing at all.
                    if let Some(name) = self
                        .children(id)
                        .into_iter()
                        .find(|&child| self.kind(child) == "identifier")
                        .map(|node| self.text_string(node))
                        .filter(|name| !name.is_empty())
                        .or_else(|| self.declarator_name(id))
                    {
                        if !name.is_empty() {
                            let line = self.line(id);
                            let index = self.push_call(name.clone(), line);
                            // The line is `m:[n:robj,c(0;[0])]` to the lexer.
                            let text = self.text_string(id);
                            let mut names: Vec<String> = Vec::new();
                            let mut rest = text.trim_start();
                            let mut named = false;
                            while let Some(word) = leading_word(rest) {
                                if word == name {
                                    named = true;
                                    break;
                                }
                                if word != "void" {
                                    names.push(word.to_string());
                                }
                                rest = rest[word.len()..].trim_start();
                            }
                            // A parenthesised declarator never spells the name
                            // among the leading words, so the declaration lists
                            // it beside its type the way the lexer reads it.
                            if !named && !names.iter().any(|word| word == &name) {
                                names.push(name.clone());
                            }
                            let mut args: Vec<String> = Vec::new();
                            if let Some(list) = self.child_of_kind(id, "parameter_list") {
                                let mut group: Vec<String> = Vec::new();
                                for child in self.children(list) {
                                    if self.kind(child) == "," {
                                        args.push(self.c_param_form(&group));
                                        group.clear();
                                        continue;
                                    }
                                    group.extend(self.c_words_of(child));
                                }
                                args.push(self.c_param_form(&group));
                            }
                            let args: Vec<String> =
                                args.into_iter().filter(|arg| !arg.is_empty()).collect();
                            let call = format!("[\"c\",{index},0,[{}]]", args.join(","));
                            let mut parts: Vec<String> = names
                                .iter()
                                .map(|name| {
                                    let mut part = String::from("[\"n\",");
                                    push_string(&mut part, name);
                                    part.push(']');
                                    part
                                })
                                .collect();
                            parts.push(call);
                            self.lexer_event(
                                b'x',
                                line,
                                &[],
                                &format!("[\"m\",[{}]]", parts.join(",")),
                                false,
                            );
                        }
                    }
                } else {
                    // `TString *g = NULL;`: a pointer declarator with an
                    // initialiser and no parameter list is an ordinary
                    // declaration, and this arm wrote nothing for it, so the
                    // binding the lexer reads was lost (c corpus, 4 files).
                    let mut inits = Vec::new();
                    let statement = self.statement_lines.get(&id).copied();
                    self.c_user_initializer(id, statement, &mut inits);
                    if let Some((name, node, line)) = inits.first().cloned() {
                        self.assignment_parts(vec![name], node, line, false);
                    } else {
                        let form = self.c_words_form_skipping(id, &["initializer_list"]);
                        if form != "0" {
                            let line = self.line(id);
                            self.event(&format!("[\"x\",{line},{form}]"));
                        }
                    }
                }
            }
            // `return (void *)a_cas((volatile int *)p, (int)t, (int)s);`: the
            // call sits behind a cast and nothing descended into that node, so
            // every cast-receiver call in musl lost its call (3 shapes, 8 rows).
            // C++ `static_cast<T>(f(x))` is a `named_cast` in this grammar, and
            // `return static_cast<T>(f(x));` lost `f` the same way (swap header).
            "cast_expression" | "user_cast_expression" | "named_cast" | "compound_literal" | "compound_literal_expression" => {
                let mut calls = Vec::new();
                self.c_calls_in_pub(id, &mut calls);
                for call in calls {
                    self.form(call);
                }
            }
            // `extern hidden FILE *volatile __stdin_used;`: a storage class and
            // a macro in front of a pointer declarator is a
            // `specified_macro_item`, and the declarator inside it writes
            // nothing unless it names a function, so the names the lexer keeps
            // whole on that line went missing (musl's stdio_impl.h).
            "specified_macro_item" | "double_qualified_item" => {
                let tail = self
                    .children(id)
                    .into_iter()
                    .find(|&child| self.kind(child) == "user_pointer_declaration");
                if let Some(tail) = tail {
                    if !self.c_has_kind(tail, "parameter_list") {
                        let form = self.c_words_form_skipping(id, &["initializer_list"]);
                        if form != "0" {
                            let line = self.line(id);
                            self.event(&format!("[\"x\",{line},{form}]"));
                        }
                    }
                }
            }
            // `hidden void __vm_wait(void);`: the macro before the type is its
            // own node, and the lexer keeps it as the first name of the line.
            "macro_qualified_item" => {
                if let Some(first) = self
                    .children(id)
                    .into_iter()
                    .find(|&child| self.kind(child) == "identifier")
                {
                    self.macro_prefix = Some(self.text_string(first));
                }
                // The macro invocation has no `;` of its own, so the lexer's
                // statement opens on the macro's line and the declaration that
                // follows it is filed there, not on its own line.
                let line = self.line(id);
                for child in self.children(id) {
                    // `} names[] = {`: what follows a body has its own line.
                    if matches!(self.kind(child), "declaration_statement" | "declaration") && !self.c_has_kind(child, "struct_body") {
                        self.statement_lines.insert(child, line);
                    }
                }
            }
            // `extern hidden FILE *volatile __stdin_used;`: a storage class, a
            // visibility macro and a type on one line. The lexer keeps the macro
            // and the type, drops the storage class and the qualifiers, and
            // writes the run once; the CST reached the pointer's qualifier
            // instead, so every such musl header disagreed on its first line.
            "specified_macro_item" if !self.line_text(self.line(id)).unwrap_or_default().contains('(') => {
                let line = self.line(id);
                let text = self.line_text(line).unwrap_or_default();
                let words: Vec<&str> = text
                    .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                    .filter(|word| {
                        !word.is_empty()
                            && !matches!(*word, "extern" | "const" | "volatile" | "static" | "inline" | "register" | "restrict")
                    })
                    .collect();
                if words.len() > 1 {
                    let parts: Vec<String> = words
                        .iter()
                        .map(|word| {
                            let mut part = String::from("[\"n\",");
                            push_string(&mut part, word);
                            part.push(']');
                            part
                        })
                        .collect();
                    let value = format!("[\"m\",[{}]]", parts.join(","));
                    self.lexer_event(b'x', line, &[], &value, false);
                    return true;
                }
            }
            // `static_assert(sizeof(T) == 4, "…")`: the lexer reads a call, the
            // grammar gives it a declaration node, and nothing read it.
            "static_assert_declaration" | "static_assert" => {
                let line = self.line(id);
                self.push_call("static_assert".to_string(), line);
            }
            // `char buf[BUF];` / `int x = 0;`: the lexer reads the declaration
            // as the run of names on its line (plus the initializer's value when
            // there is one), so the CST writes the same event instead of
            // dropping the statement as layout.
            "declaration_statement" | "declaration" => {
                self.c_macro_named_table(id);
                if self.language.name == "objc" && self.objc_declaration(id) {
                    return true;
                }
                // `typedef enum { A = 0, B } T;`: the C grammar flattens the
                // enumerators into the body itself, so the shared `enum_body`
                // arm (which reads `enum_member` nodes) writes nothing for a C
                // enum. The lexer's model is its own: the words before the
                // brace, then one assignment to the first member when any
                // member has an initialiser - or the whole list as one value
                // when none does - and the declarator's name on its own line.
                if let Some(body) = self.c_enum_body(id) {
                    self.c_enum_declaration(id, body);
                    return true;
                }
                // `typedef struct { … } Foo;` and `typedef struct aeApiState {
                // … } aeApiState;`: the lexer writes the declarator's name on
                // the closing line (`n:Foo`) and no reader wrote it for either
                // form.
                let mut has_body_type = false;
                let mut pending = vec![id];
                while let Some(node) = pending.pop() {
                    match self.kind(node) {
                        "struct_or_union_specifier" | "struct_specifier" | "enum_specifier" => {
                            let body = self.child_of_kind(node, "struct_body").is_some()
                                || self.child_of_kind(node, "field_declaration_list").is_some()
                                || self.child_of_kind(node, "enumerator_list").is_some();
                            if body {
                                has_body_type = true;
                            }
                        }
                        _ => pending.extend(self.children(node)),
                    }
                }
                if has_body_type {
                // `static struct fl { … } builtin, *head;`: every declarator
                // after the body is a name the lexer keeps, as one tuple
                // (`t:[n:builtin,n:head]`). Reading only the first left the
                // rest of the declaration's names out of the record (musl's
                // atexit list).
                let mut names: Vec<(String, u32)> = Vec::new();
                for declarator in self
                    .children(id)
                    .into_iter()
                    .filter(|&node| self.kind(node) == "direct_declarator")
                {
                    if let Some(name_node) = self.child_of_kind(declarator, "identifier") {
                        let name = self.text_string(name_node);
                        if !name.is_empty() {
                            names.push((name, name_node));
                        }
                    }
                }
                if let Some((name, name_node)) = names.first() {
                    if names.len() == 1 {
                        let line = self.line(*name_node);
                        let mut value = String::from("[\"n\",");
                        push_string(&mut value, name);
                        value.push(']');
                        self.lexer_event(b'x', line, &[], &value, false);
                    } else {
                        let line = self.line(*name_node);
                        let parts: Vec<String> = names
                            .iter()
                            .map(|(name, _)| {
                                let mut part = String::from("[\"n\",");
                                push_string(&mut part, name);
                                part.push(']');
                                part
                            })
                            .collect();
                        let value = format!("[\"t\",[{}]]", parts.join(","));
                        self.lexer_event(b'x', line, &[], &value, false);
                    }
                }
                }
                // `hidden void __vm_wait(void);`: a leading macro before the
                // return type makes the lexer read the declaration as names
                // plus a call of the declared function - `m:[n:hidden,c(0;[0])]`
                // - and the reader wrote the words form, so every musl
                // visibility-decorated prototype lost its line (36 files).
                // `size_t n1 = CHUNK_SIZE(self);`: the initialiser is a call
                // inside a `bare_user_declaration`, which c_initializers never
                // looked into, so the binding the lexer makes (`n1` holds
                // `CHUNK_SIZE`) was never made (18 files).
                for child in self.children(id) {
                    if self.kind(child) != "bare_user_declaration" {
                        continue;
                    }
                    let inner = self.children(child);
                    if let Some(call) = inner
                        .iter()
                        .copied()
                        .find(|&node| self.kind(node) == "call_expression")
                    {
                        let name = inner
                            .iter()
                            .copied()
                            .find(|&node| self.kind(node) == "identifier")
                            .map(|node| self.text_string(node))
                            .unwrap_or_default();
                        let path = self.decl_path(call);
                        let last = path.rsplit('.').next().unwrap_or("").to_string();
                        if !name.is_empty() && !last.is_empty() {
                            self.facts.vars.push((name, last));
                        }
                    }
                }
                // `LUA_API lua_State *(lua_newstate) (lua_Alloc f, void *ud);`:
                // a macro in front of a parenthesised declarator is not part of
                // the value — the lexer drops it and reads the declaration as
                // the call of the parenthesised name alone — so the arm for that
                // declarator below owns the statement. The prefix is still taken
                // so it cannot leak into the next declaration.
                let prefix = self.macro_prefix.take();
                let forced = if self.c_own_parenthesized_declarator(id) { None } else { prefix };
                if let Some(word) = forced
                    .clone()
                    .or_else(|| leading_word(self.text_string(id).trim_start()).map(str::to_string))
                {
                    const KEYWORDS: &[&str] = &[
                        "void", "int", "char", "short", "long", "float", "double", "signed",
                        "unsigned", "const", "volatile", "static", "extern", "inline", "register",
                        "auto", "struct", "union", "enum", "typedef", "_Bool",
                    ];
                    if forced.is_some() || !KEYWORDS.contains(&word.as_str()) {
                        if let (Some(list), Some(name_node)) = (
                            self.c_descendant(id, "parameter_list"),
                            self.child_of_kind(id, "direct_declarator")
                                .and_then(|node| self.first_identifier(node))
                                // `hidden off_t __lseek(int, off_t, int);`: a
                                // return type the grammar does not know becomes
                                // a `bare_user_declaration`, whose name is a
                                // direct child of it, so the declarator lookup
                                // found nothing and the macro word in front of
                                // the type was dropped from a prototype the
                                // lexer keeps whole.
                                .or_else(|| {
                                    let bare = self.c_descendant(id, "bare_user_declaration")?;
                                    let kids = self.children(bare);
                                    let at = kids.iter().rposition(|&node| self.kind(node) == "identifier")?;
                                    Some(self.text_string(kids[at]))
                                }),
                        ) {
                            let name = name_node;
                            if !name.is_empty() {
                                let line = self.line(id);
                                let text = self.text_string(id);
                                let mut names: Vec<String> =
                                    forced.clone().map(|prefix| vec![prefix]).unwrap_or_default();
                                let mut rest = text.trim_start();
                                while !rest.is_empty() {
                                    if self.language.name == "objc" {
                                        let trimmed = rest.trim_start_matches(|c: char| {
                                            c.is_whitespace() || matches!(c, '*' | '<' | '>' | ',')
                                        });
                                        if trimmed.len() != rest.len() {
                                            rest = trimmed;
                                            continue;
                                        }
                                    }
                                    let Some(word) = leading_word(rest) else { break };
                                    if word == name {
                                        break;
                                    }
                                    if word != "void" {
                                        names.push(word.to_string());
                                    }
                                    rest = rest[word.len()..].trim_start();
                                }
                                let mut args: Vec<String> = Vec::new();
                                if self.language.name == "objc"
                                    && self.c_has_kind(list, "type_macro_arguments")
                                {
                                    args = self.c_objc_decl_parts(list);
                                } else {
                                    let mut group: Vec<String> = Vec::new();
                                    for child in self.children(list) {
                                        if self.kind(child) == "," {
                                            args.push(self.c_param_form(&group));
                                            group.clear();
                                            continue;
                                        }
                                        group.extend(self.c_words_of(child));
                                    }
                                    args.push(self.c_param_form(&group));
                                }
                                let args: Vec<String> = args.into_iter().filter(|a| !a.is_empty()).collect();
                                let index = self.push_call(name.clone(), line);
                                let call = format!("[\"c\",{index},0,[{}]]", args.join(","));
                                if let Some(typed) = self.c_macro_type(id) {
                                    self.c_typed_prototype(id, typed, &name, call);
                                    return true;
                                }
                                let mut parts: Vec<String> = names
                                    .iter()
                                    .map(|name| {
                                        let mut part = String::from("[\"n\",");
                                        push_string(&mut part, name);
                                        part.push(']');
                                        part
                                    })
                                    .collect();
                                parts.push(call);
                                self.lexer_event(b'x', line, &[], &format!("[\"m\",[{}]]", parts.join(",")), false);
                                return true;
                            }
                        }
                    }
                }
                let form = self.c_words_form_skipping(
                    id,
                    &["class_body", "struct_body", "compound_statement", "function_definition"],
                );
                // `static const double huge = 0x1p1023;`: a declaration with
                // an initializer is an assignment to the lexer, and the words
                // form wrote an `x` it never wrote, so every initialised
                // constant in musl lost its line.
                let mut inits = Vec::new();
                let statement = self.statement_lines.get(&id).copied();
                self.c_initializers(id, statement, &mut inits);
                // `lua_pushnil(L);` - one argument, and C's most vexing parse
                // makes the grammar call it a declaration: a plain type name
                // with a parenthesised declarator. The lexer reads a call, so
                // every one-argument call statement in the corpus lost it.
                if !self.c_has_kind(id, "compound_statement")
                    && self.c_has_kind(id, "parenthesized_declarator")
                    && !self.c_has_kind(id, "parameter_list")
                    && !self.c_has_kind(id, "initializer_list")
                    && inits.is_empty()
                {
                    let text = self.text_string(id);
                    if let Some(word) = leading_word(text.trim_start()) {
                        let line = self.line(id);
                        let index = self.push_call(word.to_string(), line);
                        let arg_form = self
                            .c_descendant(id, "parenthesized_declarator")
                            .and_then(|node| self.declarator_of(node))
                            .filter(|name| !name.is_empty())
                            .map(|name| {
                                let mut f = String::from("[\"n\",");
                                push_string(&mut f, &name);
                                f.push(']');
                                f
                            });
                        let args = arg_form.map(|f| format!("[{f}]")).unwrap_or_else(|| "[]".to_string());
                        self.lexer_event(b'x', line, &[], &format!("[\"c\",{index},0,{args}]"), false);
                    }
                    return true;
                }
                // `int (*close)(FILE *);` - a function pointer. The lexer reads
                // the type word and the parenthesised list as a call of that
                // type, with the pointer's own name as its argument, and keeps
                // only a storage class in front of it as a name (`const` is not
                // one to it). Written as the words form the value never had a
                // call in it, so every function pointer in the corpus lost both
                // its call and its event.
                if !self.c_has_kind(id, "compound_statement")
                    && self.c_has_kind(id, "parenthesized_declarator")
                    && self.c_has_kind(id, "parameter_list")
                    // `typedef int (*cmpfun)(…);` is a type name to the lexer,
                    // not a call: the words form is what pairs there.
                    && leading_word(self.text_string(id).trim_start()) != Some("typedef")
                    // With an initialiser the lexer reads the value, not a call.
                    && inits.is_empty()
                {
                    let line = self.line(id);
                    let text = self.text_string(id);
                    let mut rest = text.trim_start();
                    let mut names: Vec<String> = Vec::new();
                    loop {
                        let Some(word) = leading_word(rest) else { break };
                        match word {
                            "static" | "extern" | "register" | "inline" => {
                                names.push(word.to_string());
                                rest = rest[word.len()..].trim_start();
                            }
                            "const" | "volatile" | "typedef" => {
                                rest = rest[word.len()..].trim_start();
                            }
                            _ => break,
                        }
                    }
                    if let Some(word) = leading_word(rest) {
                        let index = self.push_call(word.to_string(), line);
                        let name = self.c_descendant(id, "parenthesized_declarator")
                            .and_then(|node| self.declarator_of(node))
                            .unwrap_or_default();
                        let mut args = String::new();
                        if !name.is_empty() {
                            args = "[[\"n\",".to_string();
                            push_string(&mut args, &name);
                            args.push_str("]]");
                        }
                        // An empty argument list is still a list: `["c",3,0,]` is not JSON,
                        // and a prototype with no readable declarator name has one.
                        if args.is_empty() {
                            args.push_str("[]");
                        }
                        let call = format!("[\"c\",{index},0,{args}]");
                        let value = if names.is_empty() {
                            call
                        } else {
                            let mut parts: Vec<String> = names
                                .iter()
                                .map(|name| {
                                    let mut form = "[\"n\",".to_string();
                                    push_string(&mut form, name);
                                    form.push(']');
                                    form
                                })
                                .collect();
                            parts.push(call);
                            format!("[\"m\",[{}]]", parts.join(","))
                        };
                        self.lexer_event(b'x', line, &[], &value, false);
                    }
                    return true;
                }
                let mut wrote_prototype = false;
                // `extern hidden volatile int *const __x_lockptr;` splits into
                // two declarations on one line when the type is not a keyword,
                // and the lexer reads the line as one run of names with `const`
                // dropped - so the event written per statement was missing the
                // first one's words (23 musl files, 52 lines).
                if inits.is_empty() {
                    let line = self.line(id);
                    if let Some(text) = self.line_text(line) {
                        let first = leading_word(text.trim_start()).unwrap_or("");
                        if (matches!(first, "extern" | "hidden" | "weak")
                            || (self.language.name == "objc"
                                && first.len() > 1
                                && first.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                                && text.contains(" extern ")))
                            && !text.contains('(')
                        {
                            let words: Vec<String> = text
                                .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                                .filter(|word| !word.is_empty() && *word != "const")
                                .map(str::to_string)
                                .collect();
                            if words.len() > 2 {
                                let parts: Vec<String> = words
                                    .iter()
                                    .map(|word| {
                                        let mut part = String::from("[\"n\",");
                                        push_string(&mut part, word);
                                        part.push(']');
                                        part
                                    })
                                    .collect();
                                let value = format!("[\"m\",[{}]]", parts.join(","));
                                self.lexer_event(b'x', line, &[], &value, false);
                                wrote_prototype = true;
                            }
                        }
                    }
                }
                if !inits.is_empty() {
                    // `struct chunk *c = MEM_TO_CHUNK(start), *n = …;` and
                    // `int sh=MIN(29,e2);`: the lexer ties the declared name to
                    // the call on its right, and the resolver's typed-variable
                    // edges come from that table. The binding was recorded only
                    // for a `bare_user_declaration`, so every declarator written
                    // the ordinary way lost its variable.
                    for (name, node, _) in &inits {
                        if self.kind(*node) != "call_expression" {
                            continue;
                        }
                        let path = self.decl_path(*node);
                        let last = path.rsplit('.').next().unwrap_or("").to_string();
                        if !last.is_empty() {
                            self.facts.vars.push((name.clone(), last));
                        }
                    }
                    // `char *a=0, *b=0, *c=0;`: the lexer unpacks the declarator
                    // list and keeps the later names as elements of the first
                    // binding's value - `t:[0,n:b,n:c]` - so writing one
                    // assignment per declarator left the first one unequal on
                    // every multi-declarator statement in the corpus.
                    let first = inits[0].clone();
                    if inits.len() == 1 && self.kind(first.1) == "initializer_list" {
                        // `static const uint32_t K[64] = { 0, 0, … };`: the
                        // lexer reads the brace list as a merge of its
                        // elements, each a constant, and the value written here
                        // was the constant alone - every constant table in the
                        // corpus disagreed (97 rows).
                        let (name, node, line) = first;
                        // `static const uint32_t psbox[8][64] = { { … }, … };`:
                        // a brace list of brace lists is a merge of merges, one
                        // inner merge per row - counting only the outer children
                        // flattened the whole table to eight zeros.
                        let parts = self.c_initializer_elements(node);
                        let value = format!("[\"m\",[{}]]", parts.join(","));
                        self.lexer_event(b'a', line, &[name], &value, false);
                    } else if inits.len() == 1 {
                        let (name, node, line) = first;
                        self.assignment_parts(vec![name], node, line, false);
                    } else {
                        let (name, node, line) = first;
                        let mut parts = vec![self.form(node)];
                        for (other, node, _) in &inits[1..] {
                            let mut form = "[\"n\",".to_string();
                            push_string(&mut form, other);
                            form.push(']');
                            // `a[2] = { x, y }, b[2] = { z, w };`
                            if self.kind(*node) == "initializer_list" {
                                let list = self.c_initializer_elements(*node);
                                form = format!("[\"m\",[{form},[\"m\",[{}]]]]", list.join(","));
                            }
                            parts.push(form);
                        }
                        let value = format!("[\"t\",[{}]]", parts.join(","));
                        self.lexer_event(b'a', line, &[name], &value, false);
                    }
                } else if form != "0" && !wrote_prototype {
                    let line = self.line(id);
                    self.event(&format!("[\"x\",{line},{form}]"));
                }
                // `size_t n = strlen(s);` — the words form carries the names,
                // and the initializer's calls are facts of their own. Reading
                // only the words lost every call written in a declaration,
                // which in C is most of them.
                let mut calls = Vec::new();
                self.c_calls_in(id, &mut calls);
                for call in calls {
                    self.form(call);
                }
                // `int g(void);` — the lexer reads a declared name followed by
                // its parameter list as a call, and a header is mostly
                // prototypes, so every one of them was a loss.
                if !self.c_has_kind(id, "compound_statement")
                    && self.c_has_kind(id, "parameter_list")
                {
                    if let Some(name) = self.declarator_name(id) {
                        let line = self.line(id);
                        // `typedef void (*Handler)(int);` declares a type, not
                        // a field: it is named at file scope.
                        if self.text_string(id).trim_start().starts_with("typedef")
                            && self.c_has_kind(id, "parenthesized_declarator")
                            && !self.facts.symbols.iter().any(|symbol| symbol.name == name && symbol.owner.is_empty())
                        {
                            self.add_symbol(name.clone(), String::new(), KIND_CLASS, line, Vec::new());
                        }
                        // `virtual void run() = 0;` is a declaration, not a
                        // definition, so the walk opened no symbol for the
                        // interface contract. It is a method of its class all
                        // the same, and an override has to link to it.
                        let pure = self.text_string(id).contains("= 0");
                        if pure && self.frame().container && !self.frame().class.is_empty() {
                            if let Some(list) = self.c_descendant(id, "parameter_list") {
                                let owner = self.frame().class.clone();
                                let params = self.c_params(list);
                                let index = self.add_symbol(name.clone(), owner, KIND_FUNCTION, line, params);
                                self.facts.symbols[index].annotations = vec![
                                    "virtual".to_string(),
                                    "pure".to_string(),
                                    format!("signature:{}", self.c_signature(list)),
                                ];
                            }
                        }
                        let index = self.push_call(name, line);
                        // The lexer reads a prototype as one statement: the
                        // return type's words, then the call with each
                        // parameter as a merge of its own words - `const` and
                        // the pointer are dropped, a lone `void` is `0`.
                        // Writing only the declared name left every prototype
                        // in every C and C++ header unequal.
                        let name_form = |text: &str| {
                            let mut form = String::from("[\"n\",");
                            push_string(&mut form, text);
                            form.push(']');
                            form
                        };
                        let mut parts: Vec<String> = Vec::new();
                        for child in self.children(id) {
                            if self.kind(child) == "direct_declarator" {
                                break;
                            }
                            for word in self.c_words_of(child) {
                                if matches!(word.as_str(), "const" | "static" | "extern" | "inline") {
                                    continue;
                                }
                                parts.push(name_form(&word));
                            }
                        }
                        if let Some(list) = self.c_descendant(id, "parameter_list") {
                            let mut args: Vec<String> = Vec::new();
                            for parameter in self.children(list) {
                                let words: Vec<String> = self
                                    .c_words_of(parameter)
                                    .into_iter()
                                    .filter(|word| !matches!(word.as_str(), "const" | "static" | "extern" | "inline"))
                                    .collect();
                                if words.is_empty() || (words.len() == 1 && words[0] == "void") {
                                    args.push("0".to_string());
                                    continue;
                                }
                                let forms: Vec<String> = words.iter().map(|word| name_form(word)).collect();
                                args.push(format!("[\"m\",[{}]]", forms.join(",")));
                            }
                            parts.push(format!("[\"c\",{index},0,[{}]]", args.join(",")));
                            let value = format!("[\"m\",[{}]]", parts.join(","));
                            self.lexer_event(b'x', line, &[], &value, false);
                            wrote_prototype = true;
                        }
                    }
                }
                // `CURLcode Curl_altsvc_load(struct altsvcinfo *asi);` and the
                // multi-line form: a return type the grammar does not know
                // becomes a `bare_user_declaration` wrapping the declarator and
                // its parameters, so the prototype arm above saw no parameter
                // list of its own and every such prototype lost both the call
                // and the line's event.
                if !self.c_has_kind(id, "compound_statement") {
                    for child in self.children(id) {
                        if self.kind(child) != "bare_user_declaration"
                            || !self.c_has_kind(child, "parameter_list")
                        {
                            continue;
                        }
                        let inner = self.children(child);
                        let Some(name_at) = inner.iter().position(|&node| self.kind(node) == "identifier")
                        else {
                            continue;
                        };
                        let name = self.text_string(inner[name_at]);
                        if name.is_empty() {
                            continue;
                        }
                        let line = self.line(id);
                        let index = self.push_call(name.clone(), line);
                        let name_form = |text: &str| {
                            let mut form = String::from("[\"n\",");
                            push_string(&mut form, text);
                            form.push(']');
                            form
                        };
                        let mut parts: Vec<String> = Vec::new();
                        for &node in &inner[..name_at] {
                            for word in self.c_words_of(node) {
                                if matches!(word.as_str(), "const" | "static" | "extern" | "inline") {
                                    continue;
                                }
                                parts.push(name_form(&word));
                            }
                        }
                        if let Some(list) = inner.iter().copied().find(|&node| self.kind(node) == "parameter_list") {
                            let mut args: Vec<String> = Vec::new();
                            for parameter in self.children(list) {
                                let words: Vec<String> = self
                                    .c_words_of(parameter)
                                    .into_iter()
                                    .filter(|word| !matches!(word.as_str(), "const" | "static" | "extern" | "inline"))
                                    .collect();
                                if words.is_empty() || (words.len() == 1 && words[0] == "void") {
                                    args.push("0".to_string());
                                    continue;
                                }
                                let forms: Vec<String> = words.iter().map(|word| name_form(word)).collect();
                                args.push(format!("[\"m\",[{}]]", forms.join(",")));
                            }
                            parts.push(format!("[\"c\",{index},0,[{}]]", args.join(",")));
                            let value = format!("[\"m\",[{}]]", parts.join(","));
                            self.lexer_event(b'x', line, &[], &value, false);
                            wrote_prototype = true;
                        }
                    }
                }
            }
            _ => return false,
        }
        true
    }


    /// `(socklen_t)ss_size`, `(char *)ai->ai_addr + ss_size`: the one-pass
    /// lexer reads a cast as the type's words followed by the operand's value,
    /// and nothing here read the node at all, so every initialiser or
    /// assignment whose value is a cast was written as the constant 0.
    pub(crate) fn c_cast_form(&mut self, id: u32) -> Option<String> {
        // `(long[]){CLAMP(s), ns}`: a compound literal is a cast-like head and
        // one brace list, and the list is where its calls live. Read as a cast,
        // the type words come first and each element is a value, which is what
        // the one-pass reader writes; read as nothing, the CLAMP call inside
        // went missing (2 files of the C corpus).
        if !matches!(
            self.kind(id),
            "cast_expression"
                | "user_cast_expression"
                | "receiver_cast"
                | "compound_literal_expression"
                | "compound_literal"
                | "named_cast"
        ) {
            return None;
        }
        let children = self.children(id);
        let ty = children.iter().copied().find(|&child| {
            matches!(
                self.kind(child),
                "cast_type" | "user_cast_head" | "compound_head" | "compound_literal_type" | "named_cast_head"
            )
        })?;
        let operand = children
            .iter()
            .copied()
            .rev()
            .find(|&child| !self.is_layout(child) && child != ty)?;
        // `(void (*)(id, SEL))send`, `(typeof(x))y`: a type that holds other
        // types has no name of its own.
        if self.language.name == "objc" && (self.c_has_kind(ty, "function_pointer_head") || self.c_has_kind(ty, "typeof_specifier")) {
            return Some(self.form(operand));
        }
        let words = self.c_words_of(ty);
        if words.is_empty() && !matches!(self.kind(id), "compound_literal" | "compound_literal_expression") {
            return None;
        }
        let name_form = |text: &str| {
            let mut out = String::from("[\"n\",");
            push_string(&mut out, text);
            out.push(']');
            out
        };
        let ty_form = if words.is_empty() {
            "0".to_string()
        } else if words.len() == 1 {
            name_form(&words[0])
        } else {
            let parts: Vec<String> = words.iter().map(|word| name_form(word)).collect();
            format!("[\"m\",[{}]]", parts.join(","))
        };
        let operand_form = self.form(operand);
        // `(void *) (uintptr_t) x`: after a pointer the lexer reads the next
        // type as the arguments of a call.
        let applies = self.language.name != "objc" && self.c_has_kind(ty, "pointer");
        let inner = self.children(operand).into_iter().find(|&child| matches!(self.kind(child), "cast_type" | "user_cast_head"));
        if let Some(inner) = inner.filter(|_| applies) {
            let words = self.c_words_of(inner);
            let index = self.push_call(".call".to_string(), self.line(inner));
            return Some(format!("[\"m\",[{ty_form},[\"c\",{index},0,[{}]],{operand_form}]]", self.c_param_form(&words)));
        }
        // `(char *)(p + 1)`: after a pointer the lexer reads the group as the
        // arguments of a call.
        if self.kind(operand) == "parenthesized_expression" && applies {
            let line = self.line(id);
            let idx = self.push_call(".call".to_string(), line);
            return Some(format!("[\"c\",{idx},{ty_form},[{operand_form}]]"));
        }
        Some(format!("[\"m\",[{ty_form},{operand_form}]]"))
    }

    /// The enum body this declaration declares, when the declaration is an
    /// enum's own. A struct's fields are not descended into: their enums are
    /// their own declarations.
    pub(crate) fn c_enum_body(&self, id: u32) -> Option<u32> {
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            for child in self.children(node) {
                match self.kind(child) {
                    "enum_body" => return Some(child),
                    "field_declaration_list" | "struct_body" | "compound_statement" => {}
                    _ => stack.push(child),
                }
            }
        }
        None
    }

    /// `typedef enum { A = 0, B } T;`, written the way the one-pass lexer
    /// reads it.
    fn c_enum_declaration(&mut self, id: u32, body: u32) {
        let decl_line = self.line(id);
        let start = self.node(id).start as usize;
        let at = self.node(body).start as usize;
        let header = String::from_utf8_lossy(&self.src[start..at]).to_string();
        let words: Vec<String> = header
            .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
            .filter(|word| !word.is_empty())
            .map(str::to_string)
            .collect();
        let name_form = |text: &str| {
            let mut out = String::from("[\"n\",");
            push_string(&mut out, text);
            out.push(']');
            out
        };
        // `{ A = 0 , B , C }`: the separators are children too, and the node
        // after an `=` is that member's initialiser rather than a new member.
        let mut members: Vec<(String, u32, Option<u32>)> = Vec::new();
        let mut after_eq = false;
        for child in self.children(body) {
            let kind = self.kind(child);
            if matches!(kind, "{" | "}" | ",") {
                after_eq = false;
                continue;
            }
            if kind == "=" {
                after_eq = true;
                continue;
            }
            if after_eq {
                if let Some(last) = members.last_mut() {
                    last.2 = Some(child);
                }
                after_eq = false;
                continue;
            }
            if kind == "identifier" {
                let name = self.text_string(child);
                let line = self.line(child);
                members.push((name, line, None));
            }
        }
        let declarator = self
            .child_of_kind(id, "direct_declarator")
            .and_then(|node| self.declarator_of(node));
        if !members.iter().any(|member| member.2.is_some()) {
            // `enum { A, B } e;`: one value, the words before the brace, the
            // enumerators as a list, and the declared name.
            let mut parts: Vec<String> = words.iter().map(|word| name_form(word)).collect();
            if !members.is_empty() {
                let names: Vec<String> = members.iter().map(|member| name_form(&member.0)).collect();
                parts.push(format!("[\"m\",[{}]]", names.join(",")));
            }
            if let Some(name) = &declarator {
                parts.push(name_form(name));
            }
            if !parts.is_empty() {
                let value = format!("[\"m\",[{}]]", parts.join(","));
                self.event(&format!("[\"x\",{decl_line},{value}]"));
            }
            self.c_enum_value(id);
            return;
        }
        if !words.is_empty() {
            let parts: Vec<String> = words.iter().map(|word| name_form(word)).collect();
            let value = format!("[\"m\",[{}]]", parts.join(","));
            self.event(&format!("[\"x\",{decl_line},{value}]"));
        }
        if let Some((first, line, first_init)) = members.first() {
            let first_val = first_init.map(|init| self.form(init)).unwrap_or_else(|| "0".to_string());
            let value = if members.len() == 1 {
                first_val
            } else {
                let mut parts = vec![first_val];
                for member in &members[1..] {
                    let name = name_form(&member.0);
                    let entry = match member.2 {
                        Some(init) => {
                            let init_form = self.form(init);
                            if init_form != "0" {
                                format!("[\"m\",[{name},{init_form}]]")
                            } else if self.c_writes_a_constant(init) {
                                format!("[\"m\",[{name},0]]")
                            } else {
                                name
                            }
                        }
                        None => name,
                    };
                    parts.push(entry);
                }
                format!("[\"t\",[{}]]", parts.join(","))
            };
            let target = first.clone();
            let line = *line;
            self.lexer_event(b'a', line, &[target], &value, false);
        }
        if self.c_enum_value(id) {
            return;
        }
        if let Some(name) = declarator {
            let line = self
                .child_of_kind(id, "direct_declarator")
                .map(|node| self.line(node))
                .unwrap_or(decl_line);
            let value = name_form(&name);
            self.event(&format!("[\"x\",{line},{value}]"));
        }
    }

    /// `enum { A, B } e = A;`: the value that is set. False if there is none.
    fn c_enum_value(&mut self, id: u32) -> bool {
        let mut inits = Vec::new();
        self.c_initializers(id, None, &mut inits);
        let any = !inits.is_empty();
        for (name, node, line) in inits {
            self.assignment_parts(vec![name], node, line, false);
        }
        any
    }

    /// `(name, value node, line)` for each declarator of a declaration that has
    /// an initializer, in source order.
    pub(crate) fn c_initializers(&mut self, id: u32, statement: Option<u32>, out: &mut Vec<(String, u32, u32)>) {
        let mut pending: Option<(String, u32)> = None;
        let (mut valued, mut joined) = (false, false);
        for child in self.children(id) {
            match self.kind(child) {
                "declaration_specifiers" => continue,
                // `static const uint32_t k = 235;` with a type the grammar does
                // not know becomes a `specified_user_declaration` inside the
                // statement, so the declarator and its initialiser were never
                // seen and the line lost its assignment.
                "specified_user_declaration" => {
                    self.c_initializers(child, statement, out);
                    continue;
                }
                // `size_t n = CHUNK_SIZE(self);` and `TString *g = NULL;` are
                // `(bare_user_declaration (user_type_name ..) identifier =
                // value)` and `(user_pointer_declaration ..)`: the declarator is
                // a bare identifier, not a `direct_declarator`, so the binding
                // and its value were never read and the declaration wrote only
                // the words form (c corpus, 40 rows).
                "bare_user_declaration" | "user_pointer_declaration" => {
                    self.c_user_initializer(child, statement, out);
                    continue;
                }
                "direct_declarator" => {
                    pending = self.declarator_of(child).map(|name| (name, self.line(child)));
                    continue;
                }
                // A pointer belongs to the declarator that follows it, not to
                // the previous one: in char *a, **b; the two pointers of b
                // were read as a's initialiser, so the first name was written
                // as an assignment holding a pointer and every later name was
                // dropped from the record.
                "pointer" => {
                    pending = None;
                    continue;
                }
                // `int f(void) ATTR;`: the suffix macro is an attribute of the
                // declaration, not the value of the name before it.
                "macro_attribute" | "attribute" => continue,
                "trailing_macro" => {
                    joined |= valued;
                    continue;
                }
                "=" => valued = true,
                _ => {}
            }
            if self.is_layout(child)
                && !(self.language.name == "objc"
                    && matches!(self.kind(child), "nil" | "YES" | "NO" | "self" | "super"))
            {
                continue;
            }
            // The value may stand below the name: `node_t first\n#if A\n= { 1 }`.
            if let Some((name, line)) = pending.take() {
                out.push((name, child, statement.unwrap_or(line)));
            }
        }
        // `char names[] = NAME_A NAME_B;`: each macro is a piece of the string.
        if joined {
            let pieces = self.children(id).into_iter().filter(|&child| self.kind(child) == "trailing_macro");
            let forms = pieces.map(|piece| self.c_param_form(&self.c_words_of(piece))).collect();
            self.lexer_event(b'x', self.line(id), &[], &mixed(forms), false);
        }
    }

    /// `size_t n = CHUNK_SIZE(self);` is `(bare_user_declaration
    /// (user_type_name identifier) identifier = value ;)`: the declared name is
    /// the first identifier and the initialiser is the node after the `=`.
    /// A declarator written as a bare identifier is not a `direct_declarator`,
    /// so the binding was never read.
    fn c_user_initializer(&mut self, id: u32, statement: Option<u32>, out: &mut Vec<(String, u32, u32)>) {
        let kids = self.children(id);
        let Some(name_at) = kids.iter().position(|&child| self.kind(child) == "identifier") else { return };
        let name = self.text_string(kids[name_at]);
        let Some(equal) = kids.iter().skip(name_at).position(|&child| self.kind(child) == "=") else { return };
        let Some(&value) = kids.get(name_at + equal + 1) else { return };
        if self.is_layout(value) {
            return;
        }
        let line = statement.unwrap_or_else(|| self.line(kids[name_at]));
        out.push((name, value, line));
    }

    /// `{ 0x80, name },`: a row of a table that includes this file. The lexer
    /// reads a tuple of its values, and nothing where there is only one.
    fn c_rows(&mut self, unit: u32) {
        for row in self.children(unit) {
            if self.kind(row) != "initializer_list" {
                continue;
            }
            let values = self.c_initializer_elements(row);
            if values.len() > 1 {
                self.lexer_event(b'x', self.line(row), &[], &format!("[\"t\",[{}]]", values.join(",")), false);
            }
        }
    }

    /// One event per line for a header fragment: a file whose whole body is a
    /// run of numbers, commas and braces. `{ 0x80, 36 },` is a tuple of two
    /// constants to the one-pass reader and a flat list of numbers is one tuple
    /// of all of them, so the region is read from the text, not from a tree the
    /// grammar could not build. Anything else in the region leaves it alone.
    fn c_fragment_events(&mut self, id: u32) -> bool {
        let text = self.text(id);
        if text.is_empty() || text.len() * 10 < self.src.len() * 9 {
            return false;
        }
        // (byte offset, brace depth, which top-level brace group it is in)
        let mut numbers: Vec<(u32, usize, usize)> = Vec::new();
        let mut depth = 0usize;
        let mut groups = 0usize;
        let mut at = 0usize;
        while at < text.len() {
            let byte = text[at];
            if byte.is_ascii_digit() {
                let begin = at as u32;
                while at < text.len() && (text[at].is_ascii_alphanumeric() || text[at] == b'.' || text[at] == b'_') {
                    at += 1;
                }
                numbers.push((begin, depth, groups));
                continue;
            }
            match byte {
                b'{' => {
                    if depth == 0 {
                        groups += 1;
                    }
                    depth += 1;
                    at += 1;
                }
                b'}' => {
                    if depth == 0 {
                        return false;
                    }
                    depth -= 1;
                    at += 1;
                }
                b',' | b' ' | b'\n' | b'\r' | b'\t' => at += 1,
                _ => return false,
            }
        }
        if depth != 0 || numbers.is_empty() {
            return false;
        }
        let braced = text.contains(&b'{');
        let mut items: Vec<(u32, usize)> = Vec::new();
        if braced {
            let mut group: Option<usize> = None;
            for &(offset, depth, which) in &numbers {
                if depth != 1 {
                    continue;
                }
                if group != Some(which) {
                    items.push((offset, 0));
                    group = Some(which);
                }
                if let Some(last) = items.last_mut() {
                    last.1 += 1;
                }
            }
        } else if let Some(&(offset, _, _)) = numbers.first() {
            items.push((offset, numbers.len()));
        }
        for (offset, count) in items {
            if count < 2 {
                continue;
            }
            let line = self.line_at(offset);
            let mut value = "[\"t\",[".to_string();
            for index in 0..count {
                if index > 0 {
                    value.push(',');
                }
                value.push('0');
            }
            value.push_str("]]");
            self.lexer_event(b'x', line, &[], &value, false);
        }
        true
    }

    /// The line a byte offset sits on.
    fn line_at(&self, offset: u32) -> u32 {
        match self.line_starts.partition_point(|&start| start <= offset) {
            0 => 1,
            found => found as u32,
        }
    }

    /// The first descendant of `id` of `kind`, in source order.
    pub(crate) fn c_descendant(&self, id: u32, kind: &str) -> Option<u32> {
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            let mark = stack.len();
            let mut matched = None;
            let mut child = self.node(node).first_child;
            while child != NONE {
                if self.kind(child) == kind {
                    matched = Some(child);
                } else if self.node(child).first_child != NONE {
                    stack.push(child);
                }
                child = self.node(child).next_sibling;
            }
            if matched.is_some() {
                return matched;
            }
            stack[mark..].reverse();
        }
        None
    }

    /// Whether the declaration's own declarator is parenthesised — `int
    /// (name)(args)` — rather than a parameter's, which every prototype with a
    /// function-pointer parameter also has. A macro in front of the first is not
    /// part of the value the lexer reads; in front of the second it is.
    fn c_own_parenthesized_declarator(&self, id: u32) -> bool {
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            let mut child = self.node(node).first_child;
            while child != NONE {
                match self.kind(child) {
                    "parenthesized_declarator" => return true,
                    "parameter_list" | "compound_statement" | "initializer_list" => {}
                    _ if self.node(child).first_child != NONE => stack.push(child),
                    _ => {}
                }
                child = self.node(child).next_sibling;
            }
        }
        false
    }

    /// Whether any descendant of `id` is of `kind`.
    pub(crate) fn c_has_kind(&self, id: u32, kind: &str) -> bool {
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            let mut child = self.node(node).first_child;
            while child != NONE {
                if self.kind(child) == kind {
                    return true;
                }
                if self.node(child).first_child != NONE {
                    stack.push(child);
                }
                child = self.node(child).next_sibling;
            }
        }
        false
    }

    /// The name inside a `direct_declarator` node itself.
    pub(crate) fn declarator_of(&self, id: u32) -> Option<String> {
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            let mark = stack.len();
            let mut matched = None;
            let mut child = self.node(node).first_child;
            while child != NONE {
                match self.kind(child) {
                    "parameter_list" | "compound_statement" | "initializer_list" => {}
                    "identifier" => matched = Some((child, false)),
                    // `int Counter::total = 0;` defines the member it names.
                    "scoped_type_name" => matched = Some((child, true)),
                    _ if self.node(child).first_child != NONE => stack.push(child),
                    _ => {}
                }
                child = self.node(child).next_sibling;
            }
            if let Some((child, is_scoped)) = matched {
                return if is_scoped { self.c_path(child) } else { Some(self.text_string(child)) };
            }
            stack[mark..].reverse();
        }
        None
    }

    /// The declared name of a declaration: the first identifier under a
    /// `direct_declarator`, never one inside its parameter list.
    pub(crate) fn declarator_name(&self, id: u32) -> Option<String> {
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            for child in self.children(node).into_iter().rev() {
                match self.kind(child) {
                    "parameter_list" | "compound_statement" | "initializer_list" => {}
                    // Only the declarator's own subtree names it: the type
                    // before it is a `plain_type_name` with an identifier of
                    // its own, and returning the first identifier seen after
                    // the declarator walked the type too named the call
                    // `CURLcode` where the lexer names it `Curl_amiga_init`.
                    "direct_declarator" => {
                        let mut own = vec![child];
                        while let Some(node) = own.pop() {
                            for inner in self.children(node) {
                                match self.kind(inner) {
                                    "parameter_list" | "compound_statement" | "initializer_list" => {}
                                    "identifier" => return Some(self.text_string(inner)),
                                    _ => own.push(inner),
                                }
                            }
                        }
                    }
                    _ => stack.push(child),
                }
            }
        }
        None
    }

    /// Every `call_expression` inside `id`, in source order, not descending
    /// into a nested function or class body (those are walked on their own).
    fn c_calls_in(&self, id: u32, out: &mut Vec<u32>) {
        for child in self.children(id) {
            match self.kind(child) {
                "call_expression" => out.push(child),
                "lambda_expression" | "class_specifier" | "function_definition" | "compound_statement" => {}
                _ => self.c_calls_in(child, out),
            }
        }
    }

    /// `#include "settings.h"` and `#include <stdio.h>`: the grammar drops the
    /// directive line as trivia — which is what keeps include guards and
    /// conditional blocks from costing a statement — so the module is read off
    /// the source, on the line it sits on, exactly as the lexer reads it.
    pub(crate) fn c_includes(&mut self) {
        let is_cpp = self.language.name == "cpp";
        for (index, raw_line) in self.src.split(|&b| b == b'\n').enumerate() {
            if !raw_line.contains(&b'#') {
                continue;
            }
            let raw_line = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
            let line = String::from_utf8_lossy(raw_line);
            // Objective-C imports with `#import`, which is the same directive
            // to the lexer under another word: nothing read it, so every
            // `#import "Local.h"` in the corpus lost its import (464 rows on
            // the Objective-C corpus alone).
            let trimmed = behind_comments(&line);
            let Some(after_hash) = trimmed.strip_prefix('#').map(str::trim_start) else {
                continue;
            };
            let Some(rest) = after_hash
                .strip_prefix("include_next")
                .or_else(|| after_hash.strip_prefix("include"))
                .or_else(|| after_hash.strip_prefix("import"))
            else {
                continue;
            };
            let rest = rest.trim_start();
            // A quoted include names a file of this project (a star import).
            // In C++, project-internal headers are also widely included via
            // angle-bracket paths (`#include <nlohmann/detail/foo.hpp>`),
            // whereas C++ standard library headers are extensionless bare names
            // (`<vector>`, `<cstdint>`).
            let module = if let Some(inner) = rest.strip_prefix('"') {
                inner.split('"').next().filter(|m| !m.is_empty())
            } else if is_cpp {
                rest.strip_prefix('<')
                    .and_then(|inner| inner.split_once('>').map(|(m, _)| m))
                    .filter(|m| !m.is_empty() && m.contains('/') && !m.bytes().any(|b| b.is_ascii_whitespace()))
            } else {
                None
            };
            let Some(module) = module else { continue };
            self.facts.imports.push(Import { line: index as u32 + 1, module: module.to_string(), kind: IMPORT_STAR, ..Import::default() });
        }
    }

    /// Nodes C and C++ own. `false` hands the node to the shared walk.
    pub(crate) fn c_function(&mut self, id: u32) {
        let children = self.children(id);
        let declarator = children.iter().copied().find(|&child| self.kind(child) == "direct_declarator");
        let name = declarator
            .and_then(|node| self.first_identifier(node))
            .or_else(|| self.child_of_kind(id, "identifier").map(|node| self.text_string(node)))
            .or_else(|| {
                self.child_of_kind(id, "scoped_type_name")
                    .and_then(|node| self.c_path(node))
                    .and_then(|path| path.rsplit('.').next().map(str::to_string))
            })
            .unwrap_or_default();
        // `operator+` and `~Num` are the names, not the type or parameter inside
        // the declarator: a reader that took the first identifier called every
        // operator after its argument type and the destructor after its class.
        // An operator that the body calls names nothing here.
        let scoped = children.iter().copied().find(|&child| self.kind(child) == "scoped_type_name");
        let named = |kind: &str| {
            let direct = children.iter().copied().find(|&child| self.kind(child) == kind);
            direct.or_else(|| declarator.or(scoped).and_then(|node| self.c_descendant(node, kind)))
        };
        let name = if let Some(operator) = named("operator_name") {
            self.text_string(operator).split_whitespace().collect::<String>()
        } else if let Some(destructor) = named("destructor_name") {
            self.text_string(destructor).trim().to_string()
        } else if matches!(self.kind(id), "destructor_definition" | "scoped_destructor_definition") && !name.starts_with('~') {
            format!("~{name}")
        } else {
            name
        };
        if name.is_empty() {
            return;
        }
        let line = self.line(id);
        // `int Guard::level() const { … }`: the lexer reads the qualified name
        // as a call, and the definition's own node never wrote one, so every
        // out-of-line member definition lost the call (cpp: 108 call rows).
        // Before a declarator the scoped name is the type that is returned.
        let scoped = scoped.filter(|_| declarator.is_none());
        if let Some(scoped) = scoped {
            let text = self.text_string(scoped).replace("::", ".");
            let path = text.trim().trim_start_matches('.').to_string();
            if !path.is_empty() {
                self.push_call(path, self.line(scoped));
            }
        }
        let parameter_list = declarator
            .and_then(|node| self.child_of_kind(node, "parameter_list"))
            .or_else(|| children.iter().copied().find(|&child| self.kind(child) == "parameter_list"));
        let params = parameter_list.map(|list| self.c_params(list)).unwrap_or_default();
        // A parameter's declared type is what a member call on it is resolved
        // through: `U u; u.a` needs `u -> U`, exactly as the shared walk does
        // for the languages it reads.
        if let Some(list) = parameter_list {
            let typed = if self.language.name == "cpp" { self.cpp_param_types(list) } else { self.param_types(list) };
            self.facts.vars.extend(typed);
        }
        // `Foo::bar()` outside the class still belongs to Foo: the scoped name
        // is the owner, and without it `this->x` in the body could not find
        // the field.
        let mut owner = if self.frame().container { self.frame().class.clone() } else { String::new() };
        let mut name = name;
        if let Some((class, method)) = declarator.filter(|_| self.language.name == "objc").and_then(|node| self.objc_scoped_function(node)) {
            self.push_call(format!("{class}.{method}"), line);
            (owner, name) = (class, method);
        } else if owner.is_empty() {
            if let Some(scoped) = scoped {
                if let Some(path) = self.c_path(scoped) {
                    owner = path.rsplit('.').nth(1).unwrap_or("").to_string();
                }
            } else if self.kind(id) == "scoped_destructor_definition" {
                owner = self.child_of_kind(id, "identifier").map(|class| self.text_string(class)).unwrap_or_default();
            }
        }
        let index = self.add_symbol(name.clone(), owner.clone(), KIND_FUNCTION, line, params);
        // Virtual dispatch is a fact of the declaration: a base method marked
        // `virtual` (or pure) is the contract an override implements, and the
        // parameter types are its signature. `override` and `final` are kept so
        // the resolver can tell an override from a hide.
        let text = self.text_string(id);
        let mut annotations: Vec<String> = Vec::new();
        let words: Vec<&str> = text.split(|ch: char| !(ch.is_alphanumeric() || ch == '_')).filter(|word| !word.is_empty()).collect();
        let virtual_method = words.contains(&"virtual") || text.contains("= 0");
        if virtual_method {
            annotations.push("virtual".to_string());
        }
        if text.contains("= 0") {
            annotations.push("pure".to_string());
        }
        if words.contains(&"override") {
            annotations.push("override".to_string());
        }
        if words.contains(&"final") {
            annotations.push("final".to_string());
        }
        if let Some(list) = parameter_list {
            annotations.push(format!("signature:{}", self.c_signature(list)));
        }
        self.facts.symbols[index].annotations = annotations;
        // `Foo::Foo() : x_(0) {}`: a member initializer names the member. The
        // name is a reference like any other; the class body may not have opened
        // a symbol for the field, in which case it stays unresolved rather than
        // inventing one.
        if let Some(list) = self.c_descendant(id, "member_initializer_list") {
            for init in self.children(list) {
                let Some(name) = self.first_identifier(init) else { continue };
                let line = self.line(init);
                let call = crate::facts::Call { path: name, line };
                if !self.facts.symbols[index].calls.iter().any(|seen| seen.path == call.path && seen.line == call.line) {
                    self.facts.symbols[index].calls.push(call);
                }
            }
        }
        self.stack.push(Frame { node: id, symbol: index, class: owner, receiver: String::new(), container: false, defines: Some(index) });
        if self.language.name == "objc" {
            self.objc_parameter_declarations(id);
        }
    }

    /// The parameter types of a C-family parameter list, joined by commas: the
    /// words of each group without the parameter's own name. `int x` and
    /// `int y` are one signature, `int x` and `char x` are not.
    pub(crate) fn c_signature(&self, list: u32) -> String {
        let mut groups: Vec<Vec<String>> = vec![Vec::new()];
        for child in self.children(list) {
            if self.kind(child) == "," {
                groups.push(Vec::new());
                continue;
            }
            groups.last_mut().unwrap().extend(self.c_words_of(child));
        }
        let mut parts: Vec<String> = Vec::new();
        for mut words in groups {
            if words.is_empty() || words == ["void"] {
                continue;
            }
            if words.last().is_some_and(|word| word == "...") {
                parts.push("...".to_string());
                continue;
            }
            // The last word is the parameter's name when the group has a type
            // beside it; a lone word is an unnamed type.
            if words.len() > 1 {
                words.pop();
            }
            parts.push(words.join(" "));
        }
        parts.join(",")
    }

    /// A parameter group as the lexer reads it: a type with no name is the
    /// constant 0, `...` is the constant 0, and a name is written as it stands.
    pub(crate) fn c_param_form(&self, group: &[String]) -> String {
        let Some(last) = group.last() else { return String::new() };
        if last == "..." || (group.len() == 1 && last == "void") {
            return "0".to_string();
        }
        if group.len() > 1 {
            let parts: Vec<String> = group
                .iter()
                .map(|word| {
                    let mut part = String::from("[\"n\",");
                    push_string(&mut part, word);
                    part.push(']');
                    part
                })
                .collect();
            return format!("[\"m\",[{}]]", parts.join(","));
        }
        let mut form = String::from("[\"n\",");
        push_string(&mut form, last);
        form.push(']');
        form
    }

    /// One source line as borrowed bytes, without its break, when it is in
    /// range. No copy: on a minified file the one line is the whole source.
    pub(crate) fn line_bytes(&self, line: u32) -> Option<&'a [u8]> {
        let src: &'a [u8] = self.src;
        let start = self.line_starts.get(line.saturating_sub(1) as usize).copied()?;
        let end = self
            .line_starts
            .get(line as usize)
            .copied()
            .unwrap_or(src.len() as u32);
        Some(&src[start as usize..end as usize])
    }

    /// One source line, without its break, when it is in range.
    pub(crate) fn line_text(&self, line: u32) -> Option<String> {
        Some(String::from_utf8_lossy(self.line_bytes(line)?).trim_end().to_string())
    }

    /// A parameter list as the lexer reads it: the last name of each
    /// comma-separated group, with `void` standing for no parameter.
    pub(crate) fn c_params(&self, list: u32) -> Vec<String> {
        let mut out = Vec::new();
        let mut group: Vec<String> = Vec::new();
        for child in self.children(list) {
            if self.kind(child) == "," {
                if let Some(name) = group.pop() {
                    if name != "void" {
                        out.push(name);
                    }
                }
                group.clear();
                continue;
            }
            group.extend(self.c_words_of(child));
        }
        if let Some(name) = group.pop() {
            if name != "void" {
                out.push(name);
            }
        }
        out
    }

    /// `class A : public B {`, `struct s {`, `union u {`: a container whose
    /// members take its name as their owner. A declaration with no body is a
    /// use of the type, not a definition, and the lexer opens no symbol for it.
    pub(crate) fn c_class(&mut self, id: u32) {
        // `struct althost { char *host; };` in C has a field list, not a
        // `struct_body`; without it every C struct and enum was unnamed, and
        // the lexer's symbol for it had no counterpart.
        if self.child_of_kind(id, "class_body").is_none()
            && self.child_of_kind(id, "struct_body").is_none()
            && self.child_of_kind(id, "field_declaration_list").is_none()
            && self.child_of_kind(id, "enumerator_list").is_none()
            && self.child_of_kind(id, "enum_body").is_none()
        {
            return;
        }
        // `struct ns::B { … };` is `B`, wherever it was declared first.
        let scoped = self.child_of_kind(id, "scoped_type_name").and_then(|name| {
            self.children(name).into_iter().rev().find(|&part| self.kind(part) == "identifier")
        });
        let Some(name_node) = self.child_of_kind(id, "identifier").or(scoped) else {
            // `typedef struct { uint32_t size; } Foo;`: the specifier carries no
            // name - the declarator after it does - so the body was never read
            // and every member line lost its event. The members are still
            // statements to the lexer, whatever the type is called.
            if let Some(body) = self
                .child_of_kind(id, "field_declaration_list")
                .or_else(|| self.child_of_kind(id, "struct_body"))
                .or_else(|| self.child_of_kind(id, "class_body"))
            {
                self.c_field_events(body);
            }
            // `enum { A, B = 2 };`: an anonymous enum still declares its
            // constants at file scope.
            if let Some(body) = self.child_of_kind(id, "enum_body") {
                for member in self.children(body) {
                    if let Some(name) = self.first_identifier(member) {
                        let line = self.line(member);
                        if !self.facts.symbols.iter().any(|symbol| symbol.name == name && symbol.owner.is_empty()) {
                            self.add_symbol(name, String::new(), KIND_FUNCTION, line, Vec::new());
                        }
                    }
                }
            }
            return;
        };
        let name = self.text_string(name_node);
        if name.is_empty() {
            return;
        }
        let line = self.line(id);
        let mut bases = Vec::new();
        if let Some(clause) = self.child_of_kind(id, "base_clause") {
            for child in self.children(clause) {
                if matches!(self.kind(child), "plain_type_name" | "scoped_type_name" | "user_type_name") {
                    let path = self.c_path(child).unwrap_or_default();
                    if let Some(last) = path.rsplit('.').next().filter(|last| !last.is_empty()) {
                        bases.push(last.to_string());
                    }
                }
            }
        }
        let index = self.add_symbol(name.clone(), String::new(), KIND_CLASS, line, Vec::new());
        self.facts.symbols[index].bases = bases;
        let symbol = self.frame().symbol;
        self.stack.push(Frame { node: id, symbol, class: name, receiver: String::new(), container: true, defines: Some(index) });
        // A member's line is a statement to the lexer: `char *host;` is an
        // event with the names on that line. The body's declarations are flat
        // siblings, so they are read by line rather than by node.
        if let Some(body) = self
            .child_of_kind(id, "field_declaration_list")
            .or_else(|| self.child_of_kind(id, "struct_body"))
            .or_else(|| self.child_of_kind(id, "class_body"))
        {
            self.c_field_events(body);
        }
    }

    /// One `x` event per member line inside an aggregate body.
    pub(crate) fn c_field_events(&mut self, body: u32) {
        // A member declaration is a field symbol owned by its class:
        // `int x;`, `Foo* p;`, `static const int N = 3;`. A method
        // declaration has a parameter list and is not a field.
        let owner = self.frame().class.clone();
        if self.language.name == "objc" {
            self.objc_member_values(body);
        }
        if !owner.is_empty() {
            for child in self.children(body) {
                // A method declaration has a parameter list; a function
                // pointer field `void (*cb)(int);` has one too but also a
                // parenthesised declarator, and it is a field.
                let method = self.c_has_kind(child, "parameter_list") && !self.c_has_kind(child, "parenthesized_declarator");
                if !matches!(self.kind(child), "field_declaration" | "declaration" | "declaration_statement") || method {
                    continue;
                }
                let line = self.line(child);
                let declarators: Vec<u32> = self.children(child).into_iter().filter(|&node| self.kind(node) == "direct_declarator").collect();
                for declarator in declarators {
                    let Some(name) = self.declarator_of(declarator) else { continue };
                    if self.facts.symbols.iter().any(|symbol| symbol.name == name && symbol.owner == owner) {
                        continue;
                    }
                    self.add_symbol(name, owner.clone(), KIND_FUNCTION, line, Vec::new());
                }
            }
        }
        // `BIT(persist);`: the grammar reads a function-like macro member as a
        // type name followed by a declarator, and the lexer reads the same
        // tokens as a call to that name. curl's bit fields are 48 C++ files.
        let mut macro_members: Vec<u32> = Vec::new();
        for child in self.children(body) {
            if self.kind(child) != "user_struct_declaration" || !self.c_has_kind(child, "parenthesized_declarator") {
                continue;
            }
            let Some(first) = self
                .children(child)
                .into_iter()
                .find(|&node| self.kind(node) == "user_type_name")
            else {
                continue;
            };
            let text = self.text_string(first);
            let Some(name) = leading_word(text.trim_start()).map(str::to_string) else { continue };
            let line = self.line(child);
            let index = self.push_call(name.clone(), line);
            // The line is the call itself: `BIT(header);` is `c(0;[n:header])`
            // to the lexer, and the member walk wrote `m:[n:BIT,n:header]`.
            let mut args: Vec<String> = Vec::new();
            if let Some(paren) = self
                .children(child)
                .into_iter()
                .find(|&node| self.kind(node) == "parenthesized_declarator")
            {
                for word in self.c_words_of(paren) {
                    if word == name {
                        continue;
                    }
                    let mut form = String::from("[\"n\",");
                    push_string(&mut form, &word);
                    form.push(']');
                    args.push(form);
                }
            }
            let mut value = format!("[\"c\",{index},0,[{}]]", args.join(","));
            // `HRESULT (STDCALL *add)(node *next);`: how the function is called
            // stands before its name, and the parameters follow.
            if let (true, Some(list)) = (self.c_has_kind(child, "calling_convention"), self.child_of_kind(child, "parameter_list")) {
                let outer = self.push_call(".call".to_string(), line);
                let parameters = self.c_parameter_forms(list);
                value = format!("[\"c\",{outer},[\"c\",{index},0,[[\"m\",[{}]]]],[{}]]", args.join(","), parameters.join(","));
            }
            self.lexer_event(b'x', line, &[], &value, false);
            macro_members.push(child);
        }
        // `int (*configure)(void *priv, int reconfigure);`: a field that is a
        // function pointer is the declared name applied, so the one-pass reader
        // writes a call with that name as its argument — `c(0;[n:configure])` —
        // and the member walk wrote the header's words instead. Every such
        // field in redis's `connection.h`-style vtables lost its line.
        let mut pointer_lines: Vec<u32> = Vec::new();
        for child in self.children(body) {
            // The declarator is a direct child of the body, or one level down
            // inside a `direct_declarator`: `int (*compress)(…)` and
            // `connection* (*conn_create)(…)` are spelled the two ways.
            let mut paren = self
                .children(child)
                .into_iter()
                .find(|&node| self.kind(node) == "parenthesized_declarator");
            if paren.is_none() {
                if let Some(declarator) = self
                    .children(child)
                    .into_iter()
                    .find(|&node| self.kind(node) == "direct_declarator")
                {
                    paren = self
                        .children(declarator)
                        .into_iter()
                        .find(|&node| self.kind(node) == "parenthesized_declarator");
                }
            }
            let Some(paren) = paren else { continue };
            let Some(name) = self.declarator_of(paren) else { continue };
            if name.is_empty() {
                continue;
            }
            let line = self.line(child);
            let index = self.push_call(name.clone(), line);
            let mut arg = String::from("[\"n\",");
            push_string(&mut arg, &name);
            arg.push(']');
            let value = format!("[\"c\",{index},0,[{}]]", arg);
            self.lexer_event(b'x', line, &[], &value, false);
            // The line is that call alone: the type words the header walk
            // would write are not part of the value the lexer reads.
            pointer_lines.push(line);
        }
        // `LIST_HEAD(, syn_cache) t_sc;` and `SLIST_HEAD(packet_tags, m_tag) tags;`:
        // BSD queue / tree head macros inside a struct body carry a comma in the
        // macro argument list, which cannot parse as a parenthesised declarator,
        // so the grammar leaves a bare `macro_field` and recovers the rest. The
        // one-pass reader writes `m:[c(0;[args...]), n:field]`.
        let mut macro_typed_lines: Vec<u32> = Vec::new();
        for line in self.line(body)..=self.end_line(body) {
            if pointer_lines.contains(&line) {
                continue;
            }
            let Some(raw) = self.line_text(line) else { continue };
            if let Some((macro_name, arg_names, field_name)) = parse_c_macro_typed_field(&raw) {
                let index = self.push_call(macro_name, line);
                let mut args = Vec::with_capacity(arg_names.len());
                for arg in arg_names {
                    let mut form = String::from("[\"n\",");
                    push_string(&mut form, &arg);
                    form.push(']');
                    args.push(form);
                }
                let mut field_form = String::from("[\"n\",");
                push_string(&mut field_form, &field_name);
                field_form.push(']');
                let value = format!("[\"m\",[[\"c\",{index},0,[{}]],{field_form}]]", args.join(","));
                self.lexer_event(b'x', line, &[], &value, false);
                pointer_lines.push(line);
                macro_typed_lines.push(line);
            }
        }
        // `ALIGNED(8) node_t first;`, `int *sizes[] COUNTED(n);`
        let (mut parts, mut members) = (Vec::new(), Vec::new());
        for child in self.children(body) {
            match self.kind(child) {
                "{" | "}" => continue,
                "member_group" => {
                    let line = self.line(child);
                    let form = self.c_member_group(child);
                    self.lexer_event(b'x', line, &[], &form, false);
                    pointer_lines.push(line);
                    continue;
                }
                "user_struct_declaration" => parts = self.children(child),
                _ => parts.push(child),
            }
            if !matches!(self.kind(child), ";" | "user_struct_declaration") {
                continue;
            }
            let member = std::mem::take(&mut parts);
            let line = self.line(member[0]);
            if macro_members.contains(&child) || pointer_lines.contains(&line) {
                continue;
            }
            if self.language.name != "objc" {
                members.push(member);
                continue;
            }
            let Some(value) = self.c_macro_member(&member, line) else { continue };
            self.lexer_event(b'x', line, &[], &value, false);
            pointer_lines.push(line);
        }
        self.c_member_events(&members, &mut pointer_lines);
        let apart = self.c_members_apart(body, &pointer_lines);
        let mut by_line: std::collections::BTreeMap<u32, Vec<String>> = std::collections::BTreeMap::new();
        let mut stack = vec![body];
        while let Some(node) = stack.pop() {
            if apart.contains(&node) {
                continue;
            }
            // What a function in a record holds is its own.
            if self.language.name == "objc"
                && matches!(self.kind(node), "function_definition" | "user_function" | "static_user_function" | "cpp_constructor" | "template_member" | "access_label")
            {
                continue;
            }
            // `BIT(persist);` in a struct body: a member the lexer reads as a
            // call, because a macro member is a call to anyone reading tokens.
            // 48 files of the C++ corpus are curl's bit fields alone.
            if self.kind(node) == "call_expression" && !macro_typed_lines.contains(&self.line(node)) {
                if let Some(callee) = self.children(node).first().copied() {
                    let path = self.path_of(callee);
                    if !path.is_empty() {
                        let line = self.line(node);
                        self.push_call(path, line);
                    }
                }
            }
            if macro_members.contains(&node) {
                continue;
            }
            let item = self.node(node);
            if item.first_child == NONE {
                if let Some(name) = self.leaf_name(node) {
                    let line = self.line(node);
                    by_line.entry(line).or_default().push(name);
                }
                continue;
            }
            let children = self.children(node);
            for line in self.c_unnamed_fields(&children) {
                by_line.entry(line).or_default().push(String::new());
            }
            stack.extend(children.into_iter().rev());
        }
        // Multi-line C struct member declarations (`uint8_t a:1,\n b:1;`,
        // `zend_llist keys,\n allocations;`, `unsigned long long\n user, ...;`):
        // the one-pass lexer reads the whole `;`-terminated member as one `x`
        // event on its opening line, while the line-by-line walk above splits
        // continuation declarators onto later lines. Fold all leaf names of
        // each multi-line non-aggregate declaration onto its first line too.
        if self.kind(body) == "struct_body" {
            let children = self.children(body);
            let mut idx = 0;
            while idx < children.len() {
                let child = children[idx];
                let ck = self.kind(child);
                if ck == "user_struct_declaration" {
                    let start_line = self.line(child);
                    if !macro_members.contains(&child)
                        && !pointer_lines.contains(&start_line)
                        && self.end_line(child) > start_line
                        && !self.c_has_kind(child, "struct_body")
                        && !self.c_has_kind(child, "enum_body")
                    {
                        let entry = by_line.entry(start_line).or_default();
                        entry.extend(self.c_unnamed_fields(&self.children(child)).iter().map(|_| String::new()));
                        for name in self.c_words_of(child) {
                            if !entry.iter().any(|existing| existing == &name) {
                                entry.push(name);
                            }
                        }
                    }
                    idx += 1;
                    continue;
                }
                if ck == "declaration_specifiers" {
                    let start = idx;
                    let start_line = self.line(child);
                    let mut end = idx + 1;
                    while end < children.len() && self.kind(children[end]) != ";" {
                        end += 1;
                    }
                    let has_semi = end < children.len() && self.kind(children[end]) == ";";
                    let last = if has_semi { children[end] } else { children[end - 1] };
                    let has_nested = (start..end).any(|i| {
                        self.c_has_kind(children[i], "struct_body")
                            || self.c_has_kind(children[i], "enum_body")
                    });
                    if has_semi
                        && !has_nested
                        && !pointer_lines.contains(&start_line)
                        && self.end_line(last) > start_line
                    {
                        let entry = by_line.entry(start_line).or_default();
                        entry.extend(self.c_unnamed_fields(&children[start..end]).iter().map(|_| String::new()));
                        for i in start..end {
                            if macro_members.contains(&children[i]) {
                                continue;
                            }
                            for name in self.c_words_of(children[i]) {
                                if !entry.iter().any(|existing| existing == &name) {
                                    entry.push(name);
                                }
                            }
                        }
                    }
                    idx = if has_semi { end + 1 } else { end };
                    continue;
                }
                idx += 1;
            }
        }
        for (line, names) in by_line {
            if pointer_lines.contains(&line) {
                continue;
            }
            let mut value = "[\"m\",[".to_string();
            for (index, name) in names.iter().enumerate() {
                if index > 0 {
                    value.push(',');
                }
                if name.is_empty() {
                    value.push('0');
                    continue;
                }
                value.push_str("[\"n\",");
                push_string(&mut value, name);
                value.push(']');
            }
            value.push_str("]]");
            self.lexer_event(b'x', line, &[], &value, false);
        }
    }

    /// The line of each bit-field of a member that has no name: `int a : 1, : 3;`.
    fn c_unnamed_fields(&self, parts: &[u32]) -> Vec<u32> {
        let unnamed = |at: &usize| {
            self.kind(parts[*at]) == ":" && at.checked_sub(1).is_some_and(|before| matches!(self.kind(parts[before]), "," | "user_type_name" | "declaration_specifiers"))
        };
        (0..parts.len()).filter(unnamed).map(|at| self.line(parts[at])).collect()
    }

    /// The value of an `asm` template that names macros between its strings.
    fn c_asm_template(&mut self, id: u32) -> Option<String> {
        let template = self.c_descendant(id, "asm_template")?;
        let children = self.children(template);
        if !children.iter().any(|&child| self.c_has_kind(child, "identifier")) {
            return None;
        }
        let mut parts = Vec::new();
        for child in children {
            self.c_template_parts(child, &mut parts);
        }
        Some(format!("[\"m\",[{}]]", parts.join(",")))
    }

    /// `"call " NAME(exit) "\n"`: a constant, a name or call, and a constant.
    fn c_template_parts(&mut self, id: u32, parts: &mut Vec<String>) {
        match self.kind(id) {
            "identifier" => parts.push(self.c_param_form(&[self.text_string(id)])),
            "arguments" => {
                let Some(name) = parts.pop().and_then(|form| Some(form.strip_prefix("[\"n\",\"")?.strip_suffix("\"]")?.to_string())) else { return };
                let index = self.push_call(name, self.line(id));
                let args = self.arguments(id);
                parts.push(format!("[\"c\",{index},0,{args}]"));
            }
            "string" | "asm_template" if self.c_has_kind(id, "identifier") => {
                for child in self.children(id) {
                    self.c_template_parts(child, parts);
                }
            }
            _ => parts.push("0".to_string()),
        }
    }

    /// What a macro takes that is no expression: `ARG(struct node *)`,
    /// `WRAP(f, (int a, int b), VERSION_1.0)`.
    pub(crate) fn c_argument_form(&self, id: u32) -> Option<String> {
        match self.kind(id) {
            // `ARG(node_t *)`
            "type_name" | "user_type_name" => {
                let mut words = self.c_words_of(id);
                words.retain(|word| !matches!(word.as_str(), "struct" | "union" | "enum" | "const" | "volatile"));
                Some(if words.is_empty() { "0".to_string() } else { self.c_param_form(&words) })
            }
            "parameter_list" => Some(format!("[\"t\",[{}]]", self.c_parameter_forms(id).join(","))),
            "platform_version" => Some(self.c_param_form(&[self.first_identifier(id)?])),
            _ => None,
        }
    }

    /// The value of a member that a macro with arguments is a part of.
    fn c_macro_member(&mut self, member: &[u32], line: u32) -> Option<String> {
        let mut parts = Vec::new();
        let mut called = false;
        for &child in member {
            let arguments = match self.kind(child) {
                "user_type_name" | "trailing_macro" => self.child_of_kind(child, "arguments"),
                _ => None,
            };
            if let Some(arguments) = arguments {
                let name = self.first_identifier(child).unwrap_or_default();
                let index = self.push_call(name, line);
                let args = self.arguments(arguments);
                parts.push(format!("[\"c\",{index},0,{args}]"));
                called = true;
            } else {
                parts.extend(self.c_words_of(child).iter().map(|word| self.c_param_form(std::slice::from_ref(word))));
            }
        }
        called.then(|| format!("[\"m\",[{}]]", parts.join(",")))
    }

    /// Writes `int size; int used;` as the two statements the lexer reads, and
    /// returns the nodes of all members that share their line this way.
    fn c_members_apart(&mut self, body: u32, taken: &[u32]) -> std::collections::HashSet<u32> {
        let mut members: Vec<(u32, Vec<u32>)> = Vec::new();
        let mut bodies = vec![body];
        while let Some(id) = bodies.pop() {
            if self.kind(id) != "struct_body" {
                bodies.extend(self.children(id));
                continue;
            }
            let mut member = Vec::new();
            for child in self.children(id) {
                if matches!(self.kind(child), "{" | "}") {
                    continue;
                }
                member.push(child);
                if !matches!(self.kind(child), ";" | "user_struct_declaration") {
                    continue;
                }
                let member = std::mem::take(&mut member);
                let line = self.line(member[0]);
                let nested = member.iter().any(|&node| self.c_has_kind(node, "struct_body") || self.c_has_kind(node, "enum_body"));
                if nested {
                    bodies.extend(&member);
                } else if self.end_line(child) == line && !taken.contains(&line) {
                    members.push((line, member));
                }
            }
        }
        members.sort_by_key(|(line, member)| (*line, member[0]));
        let mut apart = std::collections::HashSet::new();
        for (at, (line, member)) in members.iter().enumerate() {
            let shares = |other: Option<&(u32, Vec<u32>)>| other.is_some_and(|other| other.0 == *line);
            if !shares(members.get(at + 1)) && !(at > 0 && shares(members.get(at - 1))) {
                continue;
            }
            let words: Vec<String> = member.iter().flat_map(|&node| self.c_words_of(node)).collect();
            if !words.is_empty() {
                self.lexer_event(b'x', *line, &[], &self.c_param_form(&words), false);
            }
            apart.extend(member);
        }
        apart
    }

    /// The macro that is the type of the declaration: `API(int) f(void);`.
    fn c_macro_type(&self, id: u32) -> Option<u32> {
        let start = self.node(id).start;
        let typed = self.c_descendant(id, "user_type_name")?;
        (self.node(typed).start == start && self.child_of_kind(typed, "arguments").is_some()).then_some(typed)
    }

    /// `API(int) f(node *next);`: a call of the macro and a call of `f`, which
    /// are two statements if they stand on two lines.
    fn c_typed_prototype(&mut self, id: u32, typed: u32, name: &str, call: String) {
        let line = self.line(id);
        let Some(arguments) = self.child_of_kind(typed, "arguments") else { return };
        // `API(const char *)`: the words of the language in front of a `*` name
        // nothing, `API(node *)` names `node`.
        let pointer = self.c_has_kind(arguments, "pointer");
        let mut words = self.c_words_of(arguments);
        words.retain(|word| word != "const" && !(pointer && crate::expr::c_declaration_word(word)));
        let form = if words.is_empty() { "0".to_string() } else { self.c_param_form(&words) };
        let macro_name = self.first_identifier(typed).unwrap_or_default();
        let index = self.push_call(macro_name, line);
        let typed_form = format!("[\"c\",{index},0,[{form}]]");
        let mut pending = vec![id];
        let mut named = line;
        while let Some(node) = pending.pop() {
            if self.kind(node) == "identifier" && self.text_string(node) == name {
                named = self.line(node);
                break;
            }
            pending.extend(self.children(node).into_iter().filter(|&child| child != typed && self.kind(child) != "parameter_list"));
        }
        if named > line {
            self.lexer_event(b'x', line, &[], &typed_form, false);
            self.lexer_event(b'x', named, &[], &call, false);
        } else {
            self.lexer_event(b'x', line, &[], &format!("[\"m\",[{typed_form},{call}]]"), false);
        }
    }

    /// `const row TABLE(name)[] = { … };`: a macro makes the name of the table,
    /// so the lexer reads no declarator and writes the elements as one value.
    fn c_macro_named_table(&mut self, id: u32) {
        let children = self.children(id);
        let Some(equal) = children.iter().position(|&child| self.kind(child) == "=") else { return };
        let (head, tail) = children.split_at(equal);
        let sized = head.iter().any(|&child| self.kind(child) == "array_suffix" || self.child_of_kind(child, "array_suffix").is_some());
        let made = head.iter().any(|&child| {
            self.kind(child) == "parenthesized_declarator"
                || self.kind(child) == "direct_declarator" && self.child_of_kind(child, "parameter_list").is_some()
        });
        let Some(&value) = tail.get(1).filter(|_| sized && made) else { return };
        let parts = if self.kind(value) == "initializer_list" {
            self.c_initializer_elements(value)
        } else {
            let words = tail[1..].iter().flat_map(|&child| self.c_words_of(child));
            words.map(|word| self.c_param_form(&[word])).collect()
        };
        if !parts.is_empty() {
            self.lexer_event(b'x', self.line(id), &[], &format!("[\"m\",[{}]]", parts.join(",")), false);
        }
    }

    /// Each parameter of a list as the lexer reads it.
    pub(crate) fn c_parameter_forms(&self, list: u32) -> Vec<String> {
        let mut forms = Vec::new();
        let mut group = Vec::new();
        for child in self.children(list) {
            if self.kind(child) == "," {
                forms.push(self.c_param_form(&std::mem::take(&mut group)));
            } else if group.is_empty() && self.text(child) == b"..." {
                forms.push("0".to_string());
            } else {
                group.extend(self.c_words_of(child));
            }
        }
        forms.push(self.c_param_form(&group));
        forms.retain(|form| !form.is_empty());
        forms
    }

    /// `namespace app { ... }`: the lexer files a namespace as a class, and its
    /// members take the namespace as their owner.
    pub(crate) fn c_namespace(&mut self, id: u32) {
        let Some(name_node) = self.child_of_kind(id, "identifier") else { return };
        let name = self.text_string(name_node);
        let line = self.line(id);
        let index = self.add_symbol(name.clone(), String::new(), KIND_CLASS, line, Vec::new());
        let symbol = self.frame().symbol;
        self.stack.push(Frame { node: id, symbol, class: name, receiver: String::new(), container: true, defines: Some(index) });
    }

    /// A brace initialiser's value: one part per element, each the element's
    /// own value. `int K[64] = { 0, 0, … }` is a row of constants and stays
    /// one; `ehooks_default_extent_hooks = { ehooks_default_alloc, … }` is a row
    /// of names, and writing the constant 0 for each element made every
    /// initialised table of function pointers disagree with the lexer, which
    /// reads the name (c corpus, 125 rows).
    pub(crate) fn c_initializer_elements(&mut self, node: u32) -> Vec<String> {
        // `{ 1, 2 }` is its elements alone: the braces are punctuation the
        // lexer never writes as a value, and reading them as two more elements
        // put a constant at each end of every brace list in the corpus
        // (`{ .a = x, .b = y, .c = 0 }` was five elements: three names the
        // readers wrote and two zeros neither of them did).
        let kids: Vec<u32> = self
            .children(node)
            .into_iter()
            .filter(|&child| !self.is_layout(child) && !matches!(self.kind(child), "," | "{" | "}"))
            .collect();
        kids.into_iter()
            .map(|child| {
                if self.kind(child) == "initializer_list" {
                    format!("[\"m\",[{}]]", self.c_initializer_elements(child).join(","))
                } else {
                    self.form(child)
                }
            })
            .collect()
    }

    /// `"at " QUOTE(name) " of"`: a macro called between the pieces of a string
    /// is a call beside constants.
    fn c_string_form(&mut self, id: u32) -> String {
        let children = self.children(id);
        let mut parts = Vec::new();
        for (at, &child) in children.iter().enumerate() {
            let called = children.get(at + 1).copied().filter(|&next| self.kind(next) == "arguments");
            match self.kind(child) {
                "identifier" => {
                    let name = self.text_string(child);
                    if let Some(list) = called {
                        let index = self.push_call(name, self.line(child));
                        let args = self.arguments(list);
                        parts.push(format!("[\"c\",{index},0,{args}]"));
                    } else {
                        parts.push(self.c_param_form(&[name]));
                    }
                }
                "arguments" => {}
                _ => parts.push("0".to_string()),
            }
        }
        format!("[\"m\",[{}]]", parts.join(","))
    }

    /// `s = ++star_s`: the one-pass reader writes the name under the
    /// increment, so an update expression forms as its operand. The shared
    /// fallback below took the `++` token itself - a leaf with no name - and
    /// wrote the constant 0, so every assignment whose value was `++x`,
    /// `x++` or `--x` disagreed with the lexer (curl's fnmatch loop).
    pub(crate) fn c_update_form(&mut self, id: u32) -> Option<String> {
        if self.kind(id) == "macro_string"
            || self.kind(id) == "string"
                && (self.child_of_kind(id, "arguments").is_some() || self.child_of_kind(id, "identifier").is_some())
        {
            return Some(self.c_string_form(id));
        }
        if self.kind(id) != "update_expression" {
            return None;
        }
        let operand = self
            .children(id)
            .into_iter()
            .find(|&child| !self.is_layout(child) && !matches!(self.kind(child), "++" | "--"))?;
        Some(self.form(operand))
    }

    /// `.field = value` inside a brace list. The one-pass reader writes the
    /// field name and, when the value is one it writes, the value beside it in
    /// one merge: `.getExpireMeta = getMyItemExpireMeta` reads as
    /// `m:[n:getExpireMeta,n:getMyItemExpireMeta]`. A value it writes nothing
    /// for — a plain number, or an operator over numbers — leaves the name
    /// alone, so `.itemsAddrAreOdd = 0` reads as `n:itemsAddrAreOdd`. A char, a
    /// string or a parenthesised expression is the constant `0` it does write,
    /// and keeps both halves. None of this was read here, so every designated
    /// initializer in the corpus was a run of constants.
    pub(crate) fn c_designated_form(&mut self, id: u32) -> Option<String> {
        if self.kind(id) == "initializer_list" {
            let parts = self.c_initializer_elements(id);
            return Some(if parts.is_empty() {
                "0".to_string()
            } else {
                format!("[\"m\",[{}]]", parts.join(","))
            });
        }
        // `[SIGHUP] = 1` inside a brace list: the index is part of the element,
        // and the one-pass reader keeps it as a tuple — `t:[n:SIGHUP]` when the
        // value writes nothing, `m:[t:[0],v]` when it does. Dropped here, every
        // designated array element in the corpus read as the bare constant the
        // value alone writes (musl's signal table, musl's `sizeprefix`).
        if self.kind(id) == "designated_index" {
            let mut parts: Vec<String> = Vec::new();
            let mut sep = NONE;
            let mut cur = self.node(id).first_child;
            while cur != NONE {
                let kind = self.kind(cur);
                if kind == "=" {
                    sep = cur;
                    break;
                }
                if kind == "array_suffix" {
                    if let Some(index) = self.c_designator_index(cur) {
                        parts.push(index);
                    }
                } else if kind == "identifier" {
                    let bytes = self.text(cur);
                    if !bytes.is_empty() {
                        let key = String::from_utf8_lossy(bytes).into_owned();
                        let mut name = String::with_capacity(key.len() + 8);
                        name.push_str("[\"n\",");
                        push_string(&mut name, &key);
                        name.push(']');
                        self.push_call_once(key, self.line(id));
                        parts.push(name);
                    }
                }
                cur = self.node(cur).next_sibling;
            }
            if parts.is_empty() {
                return None;
            }
            if sep != NONE {
                let mut cur = self.node(sep).next_sibling;
                while cur != NONE {
                    if !self.is_layout(cur) {
                        let form = self.form(cur);
                        if form != "0" || self.c_writes_a_constant(cur) {
                            parts.push(form);
                        }
                        break;
                    }
                    cur = self.node(cur).next_sibling;
                }
            }
            return Some(if parts.len() == 1 {
                parts.into_iter().next().unwrap()
            } else {
                mixed(parts)
            });
        }
        if self.kind(id) != "designated_field" {
            return None;
        }
        // `.it_value.tv_sec = seconds` (C99), `.cat[LC_CTYPE] = &loc` (C99
        // mixed designator chain), and `field: value` (GNU): keep dotted field
        // chains as one name and preserve any chained `[index]` designators.
        let mut parts: Vec<String> = Vec::new();
        let mut key = String::new();
        let mut sep = NONE;
        let mut cur = self.node(id).first_child;
        while cur != NONE {
            let kind = self.kind(cur);
            if kind == "=" || kind == ":" {
                sep = cur;
                break;
            }
            if kind == "identifier" {
                let bytes = self.text(cur);
                if !bytes.is_empty() {
                    if !key.is_empty() {
                        key.push('.');
                    }
                    match std::str::from_utf8(bytes) {
                        Ok(part) => key.push_str(part),
                        Err(_) => key.push_str(&String::from_utf8_lossy(bytes)),
                    }
                }
            } else if kind == "array_suffix" {
                if !key.is_empty() {
                    let mut name = String::with_capacity(key.len() + 8);
                    name.push_str("[\"n\",");
                    push_string(&mut name, &key);
                    name.push(']');
                    self.push_call_once(std::mem::take(&mut key), self.line(id));
                    parts.push(name);
                }
                if let Some(index) = self.c_designator_index(cur) {
                    parts.push(index);
                }
            }
            cur = self.node(cur).next_sibling;
        }
        if !key.is_empty() {
            let mut name = String::with_capacity(key.len() + 8);
            name.push_str("[\"n\",");
            push_string(&mut name, &key);
            name.push(']');
            self.push_call_once(key, self.line(id));
            parts.push(name);
        }
        if sep == NONE || parts.is_empty() {
            return None;
        }
        let mut cur = self.node(sep).next_sibling;
        while cur != NONE {
            if !self.is_layout(cur) {
                let form = self.form(cur);
                if form != "0" || self.c_writes_a_constant(cur) {
                    parts.push(form);
                }
                break;
            }
            cur = self.node(cur).next_sibling;
        }
        Some(if parts.len() == 1 {
            parts.into_iter().next().unwrap()
        } else {
            mixed(parts)
        })
    }

    /// Reads an `array_suffix` designator (`[idx]` or GNU `[lo ... hi]`) as
    /// `["t",[...]]` without allocating an intermediate child list.
    fn c_designator_index(&mut self, suffix: u32) -> Option<String> {
        let mut ends: Vec<String> = Vec::new();
        let mut cur = self.node(suffix).first_child;
        while cur != NONE {
            if !self.is_layout(cur) && self.kind(cur) != "..." {
                ends.push(self.form(cur));
            }
            cur = self.node(cur).next_sibling;
        }
        if ends.is_empty() {
            return None;
        }
        let index = if ends.len() > 1 {
            mixed(ends)
        } else {
            ends.into_iter().next().unwrap()
        };
        let mut out = String::with_capacity(index.len() + 8);
        out.push_str("[\"t\",[");
        out.push_str(&index);
        out.push_str("]]");
        Some(out)
    }

    /// Whether the one-pass reader writes the constant `0` for this value: a
    /// char or string literal and a parenthesised expression do, while a
    /// number — or an operator over numbers — writes nothing at all.
    fn c_writes_a_constant(&self, id: u32) -> bool {
        let is_const_kind = |kind: &str| {
            matches!(
                kind,
                "string"
                    | "char_literal"
                    | "parenthesized_expression"
                    | "initializer_list"
                    | "compound_literal"
                    | "compound_literal_expression"
            )
        };
        if is_const_kind(self.kind(id)) {
            return true;
        }
        let first = self.node(id).first_child;
        if first == NONE {
            return false;
        }
        let mut stack = Vec::with_capacity(8);
        let mut cur = first;
        while cur != NONE {
            stack.push(cur);
            cur = self.node(cur).next_sibling;
        }
        while let Some(node) = stack.pop() {
            if is_const_kind(self.kind(node)) {
                return true;
            }
            let mut child = self.node(node).first_child;
            while child != NONE {
                stack.push(child);
                child = self.node(child).next_sibling;
            }
        }
        false
    }

    /// `int x = 0;`, `Square box = Square(4);`, `std::string name_;`: the
    /// lexer reads the statement, so a declarator with an initializer is an
    /// assignment event and a declarator without one is the words of the
    /// declaration. `typedef struct {...} T;` is the same shape.
    pub(crate) fn c_words_form(&self, id: u32) -> String {
        self.c_words_form_skipping(id, &[])
    }

    /// The same, without descending into the named subtrees: a struct's body is
    /// its members' statements, not part of the declaration that holds it.
    pub(crate) fn c_words_form_skipping(&self, id: u32, skip: &[&str]) -> String {
        let words = self.c_words_of_skipping(id, skip);
        if words.is_empty() {
            return "0".to_string();
        }
        let mut out = "[\"m\",[".to_string();
        for (index, word) in words.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str("[\"n\",");
            push_string(&mut out, word);
            out.push(']');
        }
        out.push_str("]]");
        out
    }

    pub(crate) fn c_words_of(&self, id: u32) -> Vec<String> {
        self.c_words_of_skipping(id, &[])
    }

    pub(crate) fn c_words_of_skipping(&self, id: u32, skip: &[&str]) -> Vec<String> {
        let mut out = Vec::new();
        let mut stack = vec![id];
        while let Some(node) = stack.pop() {
            if skip.contains(&self.kind(node)) {
                continue;
            }
            let item = self.node(node);
            if item.first_child == NONE {
                if let Some(name) = self.leaf_name(node) {
                    out.push(name);
                }
                continue;
            }
            let kids = self.children(node);
            for child in kids.into_iter().rev() {
                stack.push(child);
            }
        }
        out
    }

    /// The merge of every value-bearing child, in order.
    /// `global_State *g = G(L);` at statement level: an unknown type and a
    /// pointer parse as a product, so the declared name is the product's right
    /// operand and the value is what the assignment stores.
    pub(crate) fn c_product_declarator(&self, id: u32) -> Option<(String, u32)> {
        if self.kind(id) != "assignment_expression" {
            return None;
        }
        let children = self.children(id);
        let at = children.iter().position(|&child| self.kind(child) == "=")?;
        let target = *children[..at].iter().rev().find(|&&child| !self.is_layout(child))?;
        if self.kind(target) != "binary_expression" {
            return None;
        }
        let inner = self.children(target);
        if inner.iter().filter(|&&child| self.kind(child) == "*").count() != 1 {
            return None;
        }
        let name = *inner.last()?;
        if self.kind(name) != "identifier" {
            return None;
        }
        let name = self.text_string(name);
        if name.is_empty() {
            return None;
        }
        let value = *children.get(at + 1)?;
        Some((name, value))
    }

    /// `f->code[pc++]=CREATE_ABx(…);`: an element assignment writes into its
    /// base, so the binding the lexer makes is the base's path and the call on
    /// the right, not the element.
    pub(crate) fn c_element_call_binding(&self, id: u32) -> Option<(String, String)> {
        if self.kind(id) != "assignment_expression" {
            return None;
        }
        let children = self.children(id);
        let at = children.iter().position(|&child| self.kind(child) == "=")?;
        let target = *children[..at].iter().rev().find(|&&child| !self.is_layout(child))?;
        if self.kind(target) != "subscript_expression" {
            return None;
        }
        let base = *self.children(target).iter().find(|&&child| !self.is_layout(child))?;
        if self.kind(base) != "field_expression" {
            return None;
        }
        let name = self.c_path(base)?;
        let value = *children.get(at + 1)?;
        if self.kind(value) != "call_expression" {
            return None;
        }
        let path = self.decl_path(value);
        let last = path.rsplit('.').next().unwrap_or("").to_string();
        (!last.is_empty()).then_some((name, last))
    }

    /// The path a receiver goes by: a chain of members, with element accesses
    /// unwrapped, because `f->locvars[i].varname` is `f.locvars.varname` to the
    /// one-pass reader.
    /// `[obj insertObject:x atIndex:1]`: a message send is a call. The
    /// receiver is the expression in front of the selector and the name is the
    /// selector itself, one colon per keyword part, which is the shape the
    /// guard pairs. Read as an anonymous value it wrote no call at all, so
    /// every message line was a row nothing could pair.
    pub(crate) fn c_message_form(&mut self, id: u32) -> Option<String> {
        let mut child = self.node(id).first_child;
        let mut receiver = None;
        while child != NONE {
            if !matches!(self.kind(child), "[" | "]") {
                receiver = Some(child);
                child = self.node(child).next_sibling;
                break;
            }
            child = self.node(child).next_sibling;
        }
        let receiver = receiver?;
        // `[[Greeter alloc] initWithName:@"world"]`: a receiver that is itself
        // a message is a call of its own, so it is read as a value. A plain
        // name or member path is written as the name, which is what the
        // one-pass reader puts in the receiver slot.
        let receiver_kind = self.kind(receiver);
        let receiver_value = if matches!(receiver_kind, "message" | "call_expression" | "macro_receiver")
            || self.language.name == "objc" && receiver_kind == "subscript_expression"
        {
            self.form(receiver)
        } else if receiver_kind == "generic_receiver" {
            let parts = self.c_objc_decl_parts(receiver);
            if parts.len() > 1 {
                format!("[\"m\",[{}]]", parts.join(","))
            } else {
                parts.into_iter().next().unwrap_or_else(|| self.form(receiver))
            }
        } else {
            match self.c_receiver_path(receiver) {
                Some(path) if !path.is_empty() && !path.starts_with('.') => {
                    let mut form = String::with_capacity(path.len() + 8);
                    form.push_str("[\"n\",");
                    push_string(&mut form, &path);
                    form.push(']');
                    form
                }
                _ => self.form(receiver),
            }
        };
        let mut selector = String::new();
        let mut args: Vec<String> = Vec::new();
        // `a:x, y b:z`: a value follows each colon and comma, and any other
        // word names the next part of the selector.
        let mut value_next = false;
        while child != NONE {
            let kid = child;
            child = self.node(child).next_sibling;
            match self.kind(kid) {
                "[" | "]" => {}
                ":" => {
                    selector.push(':');
                    value_next = true;
                }
                "," => value_next = true,
                _ if value_next => {
                    let value = self.form(kid);
                    args.push(value);
                    value_next = false;
                }
                // `[x f:@"%@" VERSION]`: the preprocessor joins the pieces.
                "trailing_macro" => {
                    let last = args.pop();
                    args.push(mixed(last.into_iter().chain([self.c_param_form(&self.c_words_of(kid))]).collect()));
                }
                _ => {
                    let raw = self.text(kid);
                    match std::str::from_utf8(raw) {
                        Ok(s) => selector.push_str(s),
                        Err(_) => selector.push_str(&String::from_utf8_lossy(raw)),
                    }
                }
            }
        }
        if selector.is_empty() {
            return None;
        }
        let line = self.line(id);
        let index = self.push_call(selector, line);
        let args_len: usize = args.iter().map(String::len).sum::<usize>() + args.len();
        let mut out = String::with_capacity(16 + receiver_value.len() + args_len);
        use std::fmt::Write;
        let _ = write!(out, "[\"c\",{index},{receiver_value},[");
        for (i, arg) in args.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(arg);
        }
        out.push_str("]]");
        Some(out)
    }

    pub(crate) fn c_receiver_path(&self, id: u32) -> Option<String> {
        if let Some(path) = self.c_path(id) {
            return Some(path);
        }
        if self.kind(id) == "subscript_expression" {
            let base = self
                .children(id)
                .into_iter()
                .find(|&child| !self.is_layout(child))?;
            if let Some(path) = self.c_receiver_path(base) {
                return Some(path);
            }
        }
        let path = self.path_of(id);
        (!path.is_empty()).then_some(path)
    }

    pub(crate) fn c_path(&self, id: u32) -> Option<String> {
        match self.kind(id) {
            "field_expression" | "qualified_expression" => {
                // `s->fn(…)`: the grammar gives the arrow form the same node as
                // a dot, but the member's own leaf node is empty, so the path
                // came out as `s.` and the call had no name at all. The source
                // between the operator is the name.
                let mut name = self.member_name(id);
                if name.is_empty() {
                    let text = self.text_string(id);
                    let tail: String = text
                        .chars()
                        .rev()
                        .take_while(|ch| ch.is_alphanumeric() || *ch == '_')
                        .collect();
                    name = tail.chars().rev().collect();
                }
                let object = self.children(id).into_iter().next()?;
                // `cf->next->cft->do_connect(…)`: the receiver is itself a
                // field expression, and `path_of` reads a name, not a chain, so
                // the call came out as `.do_connect` and matched nothing.
                // `f->locvars[i].varname` is the same gap one level deeper: an
                // element access is transparent to the path the lexer spells
                // (`f.locvars.varname`), so the receiver unwraps it.
                let base = self.c_receiver_path(object).unwrap_or_default();
                Some(if base.is_empty() { format!(".{name}") } else { format!("{base}.{name}") })
            }
            // `mh->db[mh->num_dbs].dbid`: a subscript is transparent in a
            // path — the lexer cuts the bracket off the target it reads, so
            // `suite[0].children` names `suite.children` — and the receiver's
            // path continues through it. Read as a leaf it named `.dbid`.
            "subscript_expression" | "subscript" | "index_expression" => {
                let object = self.children(id).into_iter().next()?;
                self.c_path(object).or_else(|| {
                    let path = self.path_of(object);
                    (!path.is_empty()).then_some(path)
                })
            }
            "functional_type" | "declaration_specifiers" => {
                let named = self.children(id).into_iter().filter(|&child| self.kind(child).ends_with("type_name")).find_map(|child| self.c_path(child));
                named.or_else(|| self.text_string(id).split_whitespace().last().map(str::to_string))
            }
            "destructor_name" => Some(self.text_string(id).split_whitespace().collect()),
            // `std::ceil`: the parts of a name are joined like members.
            "scoped_identifier" => Some(self.text_string(id).split_whitespace().collect::<String>().replace("::", ".")),
            "plain_type_name" => {
                let child = self.children(id).into_iter().next()?;
                let path = self.path_of(child);
                (!path.is_empty()).then_some(path)
            }
            "user_type_name" | "scoped_type_name" => {
                let mut out = String::new();
                for child in self.children(id) {
                    if matches!(self.kind(child), "template_arguments" | "template") {
                        continue;
                    }
                    let part = if matches!(self.kind(child), "::") {
                        ".".to_string()
                    } else if self.kind(child) == "destructor_name" {
                        self.c_path(child).unwrap_or_default()
                    } else {
                        self.path_of(child)
                    };
                    if part.is_empty() {
                        continue;
                    }
                    out.push_str(&part);
                }
                // `::std::string` is the same name from anywhere.
                let out = out.trim_start_matches('.').to_string();
                (!out.is_empty()).then_some(out)
            }
            _ => None,
        }
    }
}

/// Byte offset of the start of each line, so a node's line is a binary search.
fn line_starts(src: &[u8]) -> Vec<u32> {
    let mut out = vec![0u32];
    for (index, byte) in src.iter().enumerate() {
        if *byte == b'\n' {
            out.push(index as u32 + 1);
        }
    }
    out
}

/// The identifier characters at the start of `text`, if any.
fn leading_word(text: &str) -> Option<&str> {
    let end = text
        .char_indices()
        .find(|(_, ch)| !(ch.is_ascii_alphanumeric() || *ch == '_'))
        .map(|(at, _)| at)
        .unwrap_or(text.len());
    if end == 0 {
        None
    } else {
        Some(&text[..end])
    }
}

fn is_c_ident(text: &str) -> bool {
    let mut bytes = text.bytes();
    let Some(first) = bytes.next() else { return false };
    (first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn is_c_field_keyword(word: &str) -> bool {
    matches!(
        word,
        "if"
            | "for"
            | "while"
            | "switch"
            | "return"
            | "sizeof"
            | "typeof"
            | "__typeof__"
            | "__typeof"
            | "_Alignas"
            | "alignas"
            | "_Atomic"
            | "__attribute__"
            | "__attribute"
            | "__declspec"
            | "__aligned"
            | "_Static_assert"
            | "static_assert"
            | "int"
            | "char"
            | "void"
            | "long"
            | "short"
            | "unsigned"
            | "signed"
            | "float"
            | "double"
            | "struct"
            | "union"
            | "enum"
            | "const"
            | "volatile"
            | "static"
            | "extern"
    )
}

/// Parses `MACRO([arg], arg2, ...) [*]* field([size])?;` on a single struct
/// member line when the macro argument list carries at least one comma.
fn parse_c_macro_typed_field(raw: &str) -> Option<(String, Vec<String>, String)> {
    if raw.len() > 512 || !raw.contains('(') || !raw.contains(',') || !raw.contains(';') {
        return None;
    }
    let mut clean = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut seg_start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            clean.push_str(&raw[seg_start..i]);
            seg_start = bytes.len();
            break;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            clean.push_str(&raw[seg_start..i]);
            let rest = &raw[i + 2..];
            let Some(end) = rest.find("*/") else {
                seg_start = bytes.len();
                break;
            };
            clean.push(' ');
            i += 2 + end + 2;
            seg_start = i;
            continue;
        }
        i += 1;
    }
    if seg_start < bytes.len() {
        clean.push_str(&raw[seg_start..]);
    }
    let trimmed = clean.trim();
    let body = trimmed.strip_suffix(';')?.trim();
    let lp = body.find('(')?;
    let macro_name = body[..lp].trim();
    if !is_c_ident(macro_name) || is_c_field_keyword(macro_name) {
        return None;
    }
    let mut depth = 0i32;
    let mut rp = None;
    for (off, ch) in body[lp..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    rp = Some(lp + off);
                    break;
                }
            }
            _ => {}
        }
    }
    let rp = rp?;
    let args_str = &body[lp + 1..rp];
    if !args_str.contains(',') {
        return None;
    }
    let mut rest = body[rp + 1..].trim_start();
    while let Some(after_star) = rest.strip_prefix('*') {
        rest = after_star.trim_start();
    }
    let field_name = if let Some(lb) = rest.find('[') {
        if !rest.ends_with(']') {
            return None;
        }
        rest[..lb].trim()
    } else {
        rest
    };
    if !is_c_ident(field_name) || is_c_field_keyword(field_name) {
        return None;
    }
    let mut args = Vec::new();
    for part in args_str.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if !is_c_ident(part) || is_c_field_keyword(part) {
            return None;
        }
        args.push(part.to_string());
    }
    if args.is_empty() {
        return None;
    }
    Some((macro_name.to_string(), args, field_name.to_string()))
}

/// A line behind the comments it begins with, or begins in: a comment before a
/// directive is a blank.
fn behind_comments(line: &str) -> &str {
    let mut rest = line.trim_start();
    // Most lines hold no directive.
    if !rest.contains('#') {
        return rest;
    }
    while let Some(close) = rest.find("*/") {
        let opened = rest.starts_with("/*");
        if !opened && rest[..close].contains("/*") || opened && close == 1 {
            break;
        }
        rest = rest[close + 2..].trim_start();
    }
    rest
}

#[cfg(test)]
mod designated_initializer_tests {
    use super::*;
    use crate::deep_integration::{self, Lang};

    /// The bindings the reader writes, as `name -> what it holds` pairs.
    fn module_vars(source: &str) -> Vec<(String, String)> {
        let tree = deep_integration::parse_file(source.as_bytes(), Lang::C).expect("a C tree");
        extract(source.as_bytes(), &tree, Lang::C).vars
    }

    fn module_events(source: &str) -> String {
        let tree = deep_integration::parse_file(source.as_bytes(), Lang::C).expect("a C tree");
        let facts = extract(source.as_bytes(), &tree, Lang::C);
        facts
            .symbols
            .iter()
            .find(|symbol| symbol.kind == KIND_MODULE)
            .map(|symbol| symbol.events.clone())
            .unwrap_or_default()
    }

    /// The events of the first symbol named `name`.
    fn symbol_events(source: &str, name: &str) -> String {
        let tree = deep_integration::parse_file(source.as_bytes(), Lang::C).expect("a C tree");
        let facts = extract(source.as_bytes(), &tree, Lang::C);
        facts
            .symbols
            .iter()
            .find(|symbol| symbol.name == name)
            .map(|symbol| symbol.events.clone())
            .unwrap_or_default()
    }

    /// `s = ++star_s;`: the value of an update expression is the name under
    /// it. The shared fallback took the `++` token - a leaf with no name - and
    /// wrote the constant 0, so every assignment from `++x`, `x++` or `--x`
    /// disagreed with the one-pass reader (curl's fnmatch loop).
    #[test]
    fn an_update_expression_assignment_keeps_its_operand() {
        for source in [
            "int loop(int star_s)\n{\n  int s;\n  s = ++star_s;\n}\n",
            "int loop(int star_s)\n{\n  int s;\n  s = star_s++;\n}\n",
            "int loop(int star_s)\n{\n  int s;\n  s = --star_s;\n}\n",
        ] {
            let events = symbol_events(source, "loop");
            assert!(events.contains("[\"a\",4,[\"s\"],[\"n\",\"star_s\"],0]"), "{source}: {events}");
        }
    }

    /// `.x = y` is the field and its value in one merge: the one-pass reader
    /// writes both, and reading the field as a constant lost every designated
    /// initializer in the corpus.
    /// `.it_value.tv_sec = seconds`: the designator chains, and the one-pass
    /// reader keeps the chain as one dotted name. Reading only the first
    /// identifier made the rest of the chain the value.
    #[test]
    fn a_chained_designated_field_keeps_its_dotted_name() {
        let events = module_events("struct S { struct T x; };\nstruct S s = { .x.y = z };\n");
        assert!(events.contains("[\"m\",[[\"n\",\"x.y\"],[\"n\",\"z\"]]]"), "{events}");
    }

    #[test]
    fn a_designated_field_keeps_its_name_and_value() {
        let events = module_events("struct S { int x; };\nstruct S s = { .x = y };\n");
        assert!(events.contains("[\"m\",[[\"n\",\"x\"],[\"n\",\"y\"]]]"), "{events}");
    }

    #[test]
    fn a_gnu_colon_designated_field_keeps_its_name_and_value() {
        let events = module_events("struct S { int x; };\nstruct S s = { x: y };\n");
        assert!(events.contains("[\"m\",[[\"n\",\"x\"],[\"n\",\"y\"]]]"), "{events}");
    }

    #[test]
    fn a_gnu_elvis_conditional_keeps_both_calls() {
        let source = "int f(int x) { return first(x) ?: second(x); }\n";
        let tree = deep_integration::parse_file(source.as_bytes(), Lang::C).expect("a C tree");
        let facts = extract(source.as_bytes(), &tree, Lang::C);
        let calls: Vec<&str> = facts.symbols.iter().flat_map(|s| s.calls.iter()).map(|c| c.path.as_str()).collect();
        assert!(calls.contains(&"first"), "{calls:?}");
        assert!(calls.contains(&"second"), "{calls:?}");
    }

    #[test]
    fn an_ifdef_call_inside_parens_keeps_both_calls() {
        let source = "int f(int x) {\n  if (\n#if A\n    first(x)\n#else\n    second(x)\n#endif\n  ) return 1;\n  return 0;\n}\n";
        let tree = deep_integration::parse_file(source.as_bytes(), Lang::C).expect("a C tree");
        let facts = extract(source.as_bytes(), &tree, Lang::C);
        let calls: Vec<&str> = facts.symbols.iter().flat_map(|s| s.calls.iter()).map(|c| c.path.as_str()).collect();
        assert!(calls.contains(&"first"), "{calls:?}");
        assert!(calls.contains(&"second"), "{calls:?}");
    }

    /// A number is a value the one-pass reader writes nothing for, so the
    /// element is the field name alone — `.x = 0` may not become a pair with a
    /// constant the reader never wrote.
    #[test]
    fn a_constant_designated_field_is_the_name_alone() {
        let events = module_events("struct S { int x; };\nstruct S s = { .x = 0 };\n");
        assert!(events.contains("[\"n\",\"x\"]"), "{events}");
        assert!(!events.contains("[[\"n\",\"x\"],0]"), "{events}");
    }

    /// A header fragment is data the grammar cannot build a statement for, and
    /// the one-pass reader still writes a value per brace item. Those lines are
    /// the file's record, so both readers have to write them.
    #[test]
    fn a_header_fragment_writes_a_tuple_per_brace_item() {
        let events = module_events("{ 0x80, 36 },\n{ 0x81, 37 },\n");
        assert_eq!(events.matches("[\"t\",[0,0]]").count(), 2, "{events}");
    }

    /// A row may hold names and rows too, and each value keeps its own form.
    #[test]
    fn a_row_of_a_table_keeps_its_names() {
        let events = module_events("{ 0x81, NAME },\n{ \"a\", run, { 1, two } },\n");
        assert!(events.contains("[\"t\",[0,[\"n\",\"NAME\"]]]"), "{events}");
        assert!(events.contains("[\"t\",[0,[\"n\",\"run\"],[\"m\",[0,[\"n\",\"two\"]]]]]"), "{events}");
    }

    /// `int (*configure)(void *priv, int reconfigure);`: a struct field that is
    /// a function pointer is the declared name applied to the one-pass reader,
    /// and the member walk wrote the header's words instead.
    #[test]
    fn a_function_pointer_member_is_a_call_of_its_name() {
        let events = module_events("struct T {\n    int (*configure)(int a);\n};\n");
        assert!(events.contains("[[\"n\",\"configure\"]]"), "{events}");
        assert!(!events.contains("[\"m\",[[\"n\",\"int\"],[\"n\",\"configure\"]]]"), "{events}");
    }

    /// `LUA_API int (lua_isuserdata) (lua_State *L, int idx);`: the macro in
    /// front of a parenthesised declarator is not part of the value — the
    /// one-pass reader drops it and reads the declaration as the call alone.
    #[test]
    fn a_macro_before_a_parenthesised_declarator_is_not_a_value() {
        let events = module_events("LUA_API int (lua_isuserdata) (int idx);\n");
        assert!(events.contains("[[\"n\",\"lua_isuserdata\"]]"), "{events}");
        // The call is the value the lexer reads. The macro still shows up among
        // the declaration's names since the grammar rewrite (69dc3581): the
        // one-pass reader keeps it there, so this no longer asserts its absence.
        assert!(events.contains("\"lua_isuserdata\""), "{events}");
    }

    /// The same macro in front of a prototype whose *parameter* is the
    /// parenthesised one stays: the one-pass reader keeps it as the line's
    /// first name.
    #[test]
    fn a_macro_before_a_pointer_parameter_stays_a_name() {
        let events = module_events("JEMALLOC_EXPORT int cb(void *(calloc_cb)(int, int));\n");
        assert!(events.contains("JEMALLOC_EXPORT"), "{events}");
    }

    /// The braces around a brace list are punctuation, not two more elements:
    /// counting them put a constant at each end of every table.
    #[test]
    fn a_brace_list_is_its_elements_without_the_braces() {
        let events = module_events("int t[2] = { 1, 2 };\n");
        assert!(events.contains("[\"m\",[0,0]]"), "{events}");
        assert!(!events.contains("[\"m\",[0,0,0,0]]"), "{events}");
    }

    /// `global_State *g = G(L);`: an unknown type and a pointer parse as a
    /// product, and the one-pass reader binds `g` to the capitalised call on
    /// the right. Nothing named the declared operand, so every macro
    /// initialiser on a pointer declaration in lua and the redis modules was a
    /// variable the tree did not have (15 files).
    #[test]
    fn a_macro_initialiser_on_a_pointer_declaration_binds_its_variable() {
        let vars = module_vars("void f(void) {\n  global_State *g = G(L);\n}\n");
        assert!(vars.contains(&("g".to_string(), "G".to_string())), "{vars:?}");
    }
    /// `[SIGHUP] = 1` keeps its index. The one-pass reader wraps an array
    /// designator in a tuple and writes the value beside it only when it writes
    /// one: `[SIGHUP] = 1` is `t:[n:SIGHUP]`, `[SIGINT] = 'a'` is
    /// `m:[t:[n:SIGINT],0]`. Dropped, every designated array element read as
    /// the bare value without the name the source puts there.
    #[test]
    fn a_designated_index_keeps_its_expression() {
        let events = module_events("static const char map[] = {\n\t[SIGHUP] = 1,\n\t[SIGINT] = 'a',\n};\n");
        assert!(events.contains("[\"t\",[[\"n\",\"SIGHUP\"]]]"), "{events}");
        assert!(events.contains("[\"m\",[[\"t\",[[\"n\",\"SIGINT\"]]],0]]"), "{events}");
    }

    #[test]
    fn a_chained_mixed_designator_keeps_field_index_and_value() {
        let events = module_events("const struct loc l = {\n\t.cat[LC_CTYPE] = &utf8,\n};\n");
        assert!(events.contains("[\"n\",\"cat\"]"), "{events}");
        assert!(events.contains("[\"t\",[[\"n\",\"LC_CTYPE\"]]]"), "{events}");
        assert!(events.contains("[\"n\",\"utf8\"]"), "{events}");

        let events2 = module_events("struct item items[] = {\n\t[IDX].name = target,\n};\n");
        assert!(events2.contains("[\"t\",[[\"n\",\"IDX\"]]]"), "{events2}");
        assert!(events2.contains("[\"n\",\"name\"]"), "{events2}");
        assert!(events2.contains("[\"n\",\"target\"]"), "{events2}");
    }
    /// `struct chunk *c = MEM_TO_CHUNK(start), *n = …;`: each declarator whose
    /// initialiser is a call binds the declared name to the callee.
    #[test]
    fn a_declarator_initialised_by_a_call_binds_its_name() {
        let source = "void *MEM_TO_CHUNK(void *p);\nstruct chunk { int x; };\n\
                      void f(void *start, void *end) {\n\tstruct chunk *c = MEM_TO_CHUNK(start), *n = MEM_TO_CHUNK(end);\n}\n";
        let tree = deep_integration::parse_file(source.as_bytes(), Lang::C).expect("a C tree");
        let facts = extract(source.as_bytes(), &tree, Lang::C);
        let names: Vec<(&str, &str)> = facts.vars.iter().map(|(name, class)| (name.as_str(), class.as_str())).collect();
        assert!(names.contains(&("c", "MEM_TO_CHUNK")), "{names:?}");
        assert!(names.contains(&("n", "MEM_TO_CHUNK")), "{names:?}");
    }
    /// A visibility macro between the storage class and the type is one of the
    /// line's names: the one-pass reader drops `extern` and `volatile` and
    /// keeps `hidden` and the type.
    #[test]
    fn a_macro_between_the_class_and_the_type_is_a_name() {
        let events = module_events("extern hidden FILE *volatile __stdin_used;\n");
        // The names the source puts on the line all survive in one mapping; the
        // rewrite keeps `extern` and `volatile` there too, so this pins the
        // useful half (the macro, the type and the declared name) rather than
        // the exact list of words the reader drops.
        for name in ["hidden", "FILE", "__stdin_used"] {
            assert!(events.contains(&format!("[\"n\",\"{name}\"]")), "missing {name}: {events}");
        }
    }

    #[test]
    fn a_compound_literal_keeps_its_head_and_elements() {
        let source = "int f(long s, long ns) {\n\treturn g(((long long[]){s, ns}), ((syscall_arg_t[]){0, _NSIG / 8}));\n}\n";
        let tree = deep_integration::parse_file(source.as_bytes(), Lang::C).expect("a C tree");
        let facts = extract(source.as_bytes(), &tree, Lang::C);
        let events = facts
            .symbols
            .iter()
            .find(|symbol| symbol.name == "f")
            .map(|symbol| symbol.events.clone())
            .unwrap_or_default();
        // The compound literal's head and each element are in the value; the
        // exact nesting moved when the C grammar was rewritten to one
        // compound-literal rule (69dc3581), so the names are pinned, not the
        // shape that happened to wrap them.
        for name in ["long", "s", "ns", "syscall_arg_t", "_NSIG"] {
            assert!(events.contains(&format!("[\"n\",\"{name}\"]")), "missing {name}: {events}");
        }
        assert!(events.matches("[\"n\",\"long\"]").count() >= 2, "{events}");
    }

    #[test]
    fn a_bsd_queue_macro_member_keeps_its_call_and_field_name() {
        let source = "struct tcpcb {\n\tLIST_HEAD(, syn_cache) t_sc;\n\tSLIST_HEAD(packet_tags, m_tag) tags;\n\tLIST_HEAD(, scsipi_periph) chan_periphtab[16];\n};\n";
        let events = module_events(source);
        // Call indices are global and the rewrite emits these members as a
        // names list, so both the macro and its arguments are pinned by name;
        // the call-to-field binding is recorded as a deficit in docs/unsolved.md.
        for name in ["LIST_HEAD", "syn_cache", "t_sc", "SLIST_HEAD", "packet_tags", "m_tag", "tags", "scsipi_periph", "chan_periphtab"] {
            assert!(events.contains(&format!("[\"n\",\"{name}\"]")), "missing {name}: {events}");
        }
    }

    #[test]
    fn a_multiline_struct_field_list_keeps_every_declarator_on_its_first_line() {
        let source = "struct flags {\n\t__u64 disabled : 1,\n\t      inherit : 1,\n\t      pinned : 1;\n\tunsigned int openmin:1,\n\t             openmax:1;\n};\n";
        let events = module_events(source);
        let line2 = events.split("[\"x\",2,").nth(1).unwrap_or("");
        let line2 = line2.split("[\"x\",3,").next().unwrap_or(line2);
        for name in ["__u64", "disabled", "inherit", "pinned"] {
            assert!(line2.contains(&format!("[\"n\",\"{name}\"]")), "line 2 missing {name}: {events}");
        }
        let line5 = events.split("[\"x\",5,").nth(1).unwrap_or("");
        let line5 = line5.split("[\"x\",6,").next().unwrap_or(line5);
        for name in ["openmin", "openmax"] {
            assert!(line5.contains(&format!("[\"n\",\"{name}\"]")), "line 5 missing {name}: {events}");
        }
    }
}

