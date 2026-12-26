//! Which files can call each other, by language.
//!
//! `index::family` gives each language one number and the resolver binds a call
//! only to a file of the same number. When two languages that do not call each
//! other share it, a Swift call finds a Java method and an Elixir module is
//! looked up as a COBOL copybook.

#![allow(dead_code)]

#[path = "../src/facts.rs"]
mod facts;
#[path = "../src/index.rs"]
mod index;
#[path = "../src/langs.rs"]
mod langs;

use std::collections::BTreeMap;

/// The languages that do call each other: C, the web, the JVM.
const TOGETHER: [&[&str]; 3] = [&["C", "CPP", "OBJC"], &["JS", "TS"], &["GROOVY", "JAVA", "KT", "SCALA"]];

#[test]
fn only_languages_that_call_each_other_share_a_family() {
    let mut families: BTreeMap<u8, Vec<&str>> = BTreeMap::new();
    let mut tags: Vec<&str> = langs::LANGUAGES.iter().map(|language| language.tag).collect();
    tags.extend(["C", "CPP", "OBJC", "M", "PL"]);
    tags.sort_unstable();
    tags.dedup();
    assert!(tags.len() >= 43, "{} languages", tags.len());
    for tag in tags {
        families.entry(index::family(tag)).or_default().push(tag);
    }
    assert!(!families.contains_key(&u8::MAX), "no number of their own: {:?}", families[&u8::MAX]);
    let shared: Vec<&[&str]> = families.values().map(Vec::as_slice).filter(|tags| tags.len() > 1).collect();
    assert_eq!(shared, TOGETHER);
}
