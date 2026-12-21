//! Rule 11 kept from now on: every function game code can call in Rust (each
//! `pub fn` of an `ActorContext` group, `src/actor/*.rs`) has a C++ method of
//! the same name in the same group of `include/nos/actor.hpp`, and the C table
//! the two sides share (`NosApi`) lists the same functions in the same order,
//! under the same version, in `cpp.rs` and `engine.h`; and what a game's library
//! shares with the engine (`engine.h`, comments left out) is pinned to that version.

use std::{collections::BTreeMap, fs, path::Path};

/// Rust functions with no C++ method of the same name, and why.
const RUST_ONLY: &[(&str, &str, &str)] = &[
    ("ComponentsGroup", "get_mut", "C++ reads another object's class (components.get) and changes it by an event; an engine component by a named function (movement.set_max_walk_speed_of)"),
];

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &str) -> String {
    fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The identifier just before the first `(` of a line, if any.
fn name_before_paren(line: &str) -> Option<&str> {
    let before = &line[..line.find('(')?];
    let start = before.rfind(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(0, |i| i + 1);
    let name = &before[start..];
    (!name.is_empty()).then_some(name)
}

/// Each Rust group with its `pub fn`s: `impl XGroup<...> {` blocks in `src/actor`.
fn rust_groups() -> BTreeMap<String, Vec<String>> {
    let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut files: Vec<_> = fs::read_dir(root().join("src/actor")).unwrap().flatten().map(|e| e.path()).collect();
    files.sort();
    for file in files {
        let source = fs::read_to_string(&file).unwrap();
        let mut group = None;
        for line in source.lines() {
            if line.starts_with("impl") {
                // `impl XGroup<'_, '_> {`, `impl<'a, 'w> ComponentsGroup<'a, 'w> {`
                let mut words = line.split(|c: char| !(c.is_alphanumeric() || c == '_'));
                group = words.find(|w| w.ends_with("Group")).map(str::to_owned);
                continue;
            }
            if line.starts_with('}') {
                group = None;
            }
            if let (Some(group), Some(rest)) = (&group, line.strip_prefix("    pub fn ")) {
                let name = rest.split(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap();
                groups.entry(group.clone()).or_default().push(name.to_owned());
            }
        }
    }
    groups
}

/// Each C++ group class with the names of its members.
fn cpp_groups() -> BTreeMap<String, Vec<String>> {
    let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut group = None;
    for line in read("include/nos/actor.hpp").lines() {
        if let Some(rest) = line.strip_prefix("class ") {
            if let Some((name, _)) = rest.split_once(" : public detail::Group") {
                group = Some(name.to_owned());
                continue;
            }
        }
        if line.starts_with("};") {
            group = None;
        }
        // Members are indented once; their bodies more.
        let member = line.starts_with("    ") && !line.starts_with("     ") && !line.trim_start().starts_with("//");
        if let (Some(group), true) = (&group, member) {
            if let Some(name) = name_before_paren(line) {
                groups.entry(group.clone()).or_default().push(name.to_owned());
            }
        }
    }
    groups
}

#[test]
fn every_rust_group_function_has_a_cpp_method() {
    let rust = rust_groups();
    let cpp = cpp_groups();
    assert!(rust.len() >= 20 && rust["WorldGroup"].contains(&"spawn".to_owned()), "found the groups: {rust:?}");
    let mut missing = Vec::new();
    for (group, functions) in &rust {
        for function in functions {
            let excused = RUST_ONLY.iter().any(|(g, f, _)| g == group && f == function);
            let there = cpp.get(group).is_some_and(|methods| methods.contains(function));
            if !there && !excused {
                missing.push(format!("{group}::{function}"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "rule 11: these have no C++ method of the same name in actor.hpp (add one, with its line in \
         NosApi in cpp.rs and engine.h, or list it in RUST_ONLY with why): {missing:?}"
    );
    for (group, function, _) in RUST_ONLY {
        assert!(rust.get(*group).is_some_and(|f| f.iter().any(|f| f == function)), "{group}::{function} is gone: take it off RUST_ONLY");
    }
}

/// The function pointers of `NosApi`, in order: `pub name: extern "C" fn` in
/// Rust, `(*name)(` in C.
fn api_rust() -> Vec<String> {
    let source = read("src/actor/cpp.rs");
    let body = source.split("pub struct NosApi {").nth(1).unwrap().split("\n}").next().unwrap();
    body.lines()
        .filter_map(|l| l.trim().strip_prefix("pub ")?.split_once(':').map(|(name, _)| name.to_owned()))
        .filter(|name| name != "version")
        .collect()
}

fn api_c() -> Vec<String> {
    let header = read("include/nos/engine.h");
    let body = header.split("struct NosApi {").nth(1).unwrap().split("\n};").next().unwrap();
    body.lines()
        .filter_map(|l| {
            let rest = &l[l.find("(*")? + 2..];
            Some(rest[..rest.find(')')?].to_owned())
        })
        .collect()
}

#[test]
fn the_c_table_is_the_same_on_both_sides() {
    let (rust, c) = (api_rust(), api_c());
    assert!(rust.len() > 100 && rust.contains(&"sound_play_with".to_owned()), "found: {rust:?}");
    assert_eq!(rust, c, "NosApi in cpp.rs and engine.h must list the same functions in the same order");
    let header = read("include/nos/engine.h");
    let version = header.split("#define NOS_API_VERSION ").nth(1).unwrap().lines().next().unwrap().trim();
    assert_eq!(version, nos_engine::actor::cpp::NOS_API_VERSION.to_string(), "NOS_API_VERSION differs");
}

/// `engine.h` without its comments and with its spaces made one: what a game's
/// library is built against, whatever the wording of its notes.
fn shared_text(header: &str) -> String {
    let mut out = String::new();
    let mut rest = header;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("/*") {
            rest = after.find("*/").map_or("", |end| &after[end + 2..]);
            out.push(' ');
        } else if let Some(after) = rest.strip_prefix("//") {
            rest = after.find('\n').map_or("", |end| &after[end..]);
        } else {
            let c = rest.chars().next().unwrap();
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// FNV-1a, 64 bits: a fingerprint that stays the same from one Rust to the next.
fn fingerprint(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

/// What the engine and a game's library share (every struct, enum number and
/// function of `engine.h`) is pinned to `NOS_API_VERSION`: a game's library is
/// built apart and may be older than the engine, and only the version tells
/// them apart. Changing anything in `engine.h` but its comments fails here until
/// the version goes up (both files) and the pair below is written again.
#[test]
fn what_a_game_library_shares_is_pinned_to_the_api_version() {
    let shared = fingerprint(&shared_text(&read("include/nos/engine.h")));
    let version = nos_engine::actor::cpp::NOS_API_VERSION;
    let pinned = (60, 0xb4da_de57_df7e_6c1d);
    // The fingerprint takes in the version's own line, so it's read after the
    // version went up.
    assert!(
        (version, shared) == pinned || version != pinned.0,
        "engine.h changed (not only its comments): raise NOS_API_VERSION in cpp.rs and engine.h first, then run \
         this test again: it says what to pin here"
    );
    assert_eq!((version, shared), pinned, "NOS_API_VERSION is now {version}: pin ({version}, {shared:#x}) here");
    // Comments and spacing don't count; a number does.
    assert_eq!(shared_text("a /* note */ b // more\n  c"), "a b c");
    assert_ne!(fingerprint("#define NOS_X 1"), fingerprint("#define NOS_X 2"));
}
