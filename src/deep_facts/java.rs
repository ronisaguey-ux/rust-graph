//! Java: the statement model the shared Go/Java arms do not cover.

use super::*;

impl<'a> Walker<'a> {
    pub(crate) fn java_enter(&mut self, id: u32) {
        match self.kind(id) {
            // `package com.example.web;`, `open module a.b {`: the lexer reads
            // the dotted name as one name, so the value is one name too.
            "package_declaration" | "module_declaration" | "requires_module_directive"
            | "exports_module_directive" | "opens_module_directive" | "uses_module_directive"
            | "provides_module_directive" => self.java_dotted_declaration(id),
            "block" | "class_body" | "enum_body" | "enum_body_declarations" | "interface_body" | "constructor_body" | "module_body" => {
                self.java_statements(id)
            }
            "if_statement" | "for_statement" | "enhanced_for_statement" | "while_statement" | "do_statement"
            | "switch_expression" | "switch_statement" => self.java_header(id),
            "switch_block_statement_group" | "switch_rule" => self.java_case(id),
            // `@RestController public class Controller {`: with an annotation in
            // front of it the lexer does not see a class at all and reads the
            // header as an expression, so the header is an `x` event here too.
            "class_declaration" | "interface_declaration" | "enum_declaration" | "record_declaration"
            | "annotation_type_declaration" => self.java_header_event(id),
            _ => {}
        }
    }

    pub(crate) fn java_header_event(&mut self, id: u32) {
        let mut parts = Vec::new();
        for child in self.children(id) {
            if matches!(
                self.kind(child),
                "class_body" | "enum_body" | "interface_body" | "annotation_type_body" | "record_body" | "constructor_body" | "type_body"
                    // A C# property's body is statements of its own.
                    | "property_body" | "property_tail"
            ) {
                continue;
            }
            let value = self.decl_value(child);
            if !value.is_empty() && value != "0" {
                parts.push(value);
            }
        }
        let value = match parts.len() {
            0 => String::new(),
            1 => parts.pop().unwrap_or_default(),
            _ => format!("[\"m\",[{}]]", parts.join(",")),
        };
        let mut line = self.line(id);
        // Swift: `@frozen` on its own line is an attribute call of its own, so the
        // header starts at the keyword after the modifiers, as the lexer's does.
        if self.language.name == "swift" {
            let first = self.children(id).into_iter().find(|&child| !matches!(self.kind(child), "modifiers" | "declaration_modifiers"));
            if let Some(first) = first {
                line = self.line(first);
            }
        }
        if !value.is_empty() {
            self.lexer_event(b'x', line, &[], &value, false);
        }
        // `@NullUnmarked enum QuantilesAlgorithm { SORTING { … } }`: with an
        // annotation in front of it the one-pass reader does not see the type
        // declaration at all — `class_head` skips Rust attributes and Scala
        // annotations but not a Java one — so it opens a plain block and reads
        // the constant list as statements. Each run of body-less constants
        // became one `x` (a tuple when a comma splits it) and each constant with
        // a body became an `x` of its own name. Nothing read them here, so every
        // annotated enum in the corpus lost its constants (java: 11 rows in
        // guava's QuantilesAlgorithm/CollectorTester, jackson's
        // EnumNaming{Ser,Des}erializationTest).
        if self.language.name == "java" && self.kind(id) == "enum_declaration" {
            self.java_enum_constants(id);
        }
    }

    /// The enum constants of an enum whose declaration the one-pass reader did
    /// not recognise: one `x` per run of body-less constants (the line of the
    /// first), and one `x` per constant that carries a class body. An
    /// unannotated enum is left alone: the plain reader opens a class frame for
    /// it, and a member of a class body binds nothing.
    pub(crate) fn java_enum_constants(&mut self, id: u32) {
        let annotated = self.child_of_kind(id, "modifiers").is_some_and(|modifiers| {
            self.children(modifiers)
                .into_iter()
                .any(|mark| matches!(self.kind(mark), "annotation" | "marker_annotation"))
        });
        if !annotated {
            return;
        }
        let Some(body) = self.child_of_kind(id, "enum_body") else {
            return;
        };
        let mut run: Vec<u32> = Vec::new();
        for child in self.children(body) {
            match self.kind(child) {
                "enum_constant" => {
                    if self.child_of_kind(child, "class_body").is_some() {
                        self.java_enum_constant_run(&mut run);
                        // `SORTING { … }` names the constant and nothing else: the
                        // one-pass reader closed the statement at the brace, and
                        // the body's members are statements of its own.
                        let head: Vec<u32> = self
                            .children(child)
                            .into_iter()
                            .take_while(|&node| self.kind(node) != "class_body")
                            .collect();
                        let value = self.decl_values(&head);
                        let line = self.line(child);
                        if !value.is_empty() && value != "0" {
                            self.lexer_event(b'x', line, &[], &value, false);
                        }
                    } else {
                        run.push(child);
                    }
                }
                // `;` starts the body proper, and its members are read as
                // statements of their own.
                "enum_body_declarations" => self.java_enum_constant_run(&mut run),
                _ => {}
            }
        }
        self.java_enum_constant_run(&mut run);
    }
