//! Corpus parse tests of the frontend.
//!
//! # Purpose
//!
//! These tests parse every Invar source file of the repository corpus
//! through the public parse entry point and assert that the parse stage
//! records no diagnostic. The corpus covers three directories:
//!
//! * the end to end driver cases of `crates/invarc/tests/cases`,
//! * the example programs of `examples`,
//! * the library modules of `library`.
//!
//! A file with the `.iv` extension inside one of these directories is
//! part of the corpus, whatever its name prefix means for the driver
//! harness. Parse level defects must surface here even when the later
//! phases of a case are not implemented yet, so the corpus stays a
//! forward looking target of the frontend.
//!
//! Three tests share this file: the corpus walk, one hand written
//! source that pins the tree shape of the round two syntax forms, and
//! one battery of malformed inputs that guards the recovery paths.
//!
//! # Testing
//!
//! The file walker uses the standard library file system interface and
//! `Vec` under the test exception documented in the lexer module
//! documentation; production code of the crate follows the arena
//! allocation policy.

use std::fs;
use std::path::{Path, PathBuf};

use invar_arena::Interner;
use invar_diagnostics::{Diagnostics, SourceMap};
use invar_frontend::ast::{AstOutput, ItemKind};
use invar_frontend::parser::parse_file;

/// One corpus directory: a label for reports and the directory itself.
struct CorpusDirectory {
    /// The label used in failure reports.
    label: &'static str,
    /// The directory relative to the repository root.
    path: &'static str,
}

/// Every corpus directory of the repository, in report order.
const CORPUS: [CorpusDirectory; 3] = [
    CorpusDirectory {
        label: "cases",
        path: "crates/invarc/tests/cases",
    },
    CorpusDirectory {
        label: "examples",
        path: "examples",
    },
    CorpusDirectory {
        label: "library",
        path: "library",
    },
];

/// Returns the repository root that holds the corpus directories.
fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Collects every `.iv` file below `directory`, sorted by path.
///
/// Subdirectories are walked recursively, so the library tree contributes
/// every module file. Sorting keeps the failure report stable across
/// file system orders.
fn collect_sources(directory: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("reading {} failed: {error}", directory.display()));
    for entry in entries {
        let entry = entry.unwrap_or_else(|error| {
            panic!(
                "reading an entry of {} failed: {error}",
                directory.display()
            )
        });
        let path = entry.path();
        if path.is_dir() {
            collect_sources(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "iv") {
            out.push(path);
        }
    }
}

/// Parses one corpus file and returns the rendered parse diagnostics.
///
/// The file registers under its repository relative path so the
/// rendered diagnostics carry the corpus location of every span. The
/// returned report is empty when the parse stage is clean.
fn parse_corpus_file(root: &Path, path: &Path) -> String {
    let source = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("reading {} failed: {error}", path.display()));
    let name = path
        .strip_prefix(root)
        .map(|relative| relative.display().to_string())
        .unwrap_or_else(|_| path.display().to_string());
    let mut interner = Interner::new();
    let mut sources = SourceMap::new();
    let mut diags = Diagnostics::new();
    let file = sources
        .register(&name, &source)
        .expect("test registration succeeds");
    let _ = parse_file(file, &source, &mut interner, &mut diags);
    let mut rendered = String::new();
    diags
        .render(&sources, &mut rendered)
        .expect("rendering succeeds");
    rendered
}

/// Every corpus file parses with zero parse diagnostics.
///
/// The failure message lists every failing file with its rendered
/// diagnostics, so one run shows all gaps at once.
#[test]
fn corpus_files_parse_clean() {
    let root = repo_root();
    let mut failures: Vec<String> = Vec::new();
    let mut total: usize = 0;
    for directory in &CORPUS {
        let path = root.join(directory.path);
        let mut sources: Vec<PathBuf> = Vec::new();
        collect_sources(&path, &mut sources);
        assert!(
            !sources.is_empty(),
            "the corpus directory {} must contain at least one source",
            path.display()
        );
        sources.sort();
        total += sources.len();
        for source in &sources {
            let rendered = parse_corpus_file(&root, source);
            if !rendered.is_empty() {
                failures.push(format!("[{}] failed:\n{rendered}", directory.label));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} corpus files failed to parse cleanly:\n\n{}",
        failures.len(),
        total,
        failures.join("\n")
    );
}

/// Parses one source and returns the tree, the interner, and the
/// rendered diagnostics.
fn parse_source(name: &str, source: &str) -> (AstOutput, Interner, String) {
    let mut interner = Interner::new();
    let mut sources = SourceMap::new();
    let mut diags = Diagnostics::new();
    let file = sources
        .register(name, source)
        .expect("test registration succeeds");
    let tree = match parse_file(file, source, &mut interner, &mut diags) {
        Ok(tree) => tree,
        Err(_) => {
            let mut rendered = String::new();
            diags
                .render(&sources, &mut rendered)
                .expect("rendering succeeds");
            panic!("the source must parse cleanly:\n{rendered}");
        }
    };
    let mut rendered = String::new();
    diags
        .render(&sources, &mut rendered)
        .expect("rendering succeeds");
    (tree, interner, rendered)
}

/// The syntax forms of round two parse cleanly and produce the
/// expected tree shape.
///
/// The source exercises every form that the corpus probe reported as a
/// gap: explicit lifetimes in reference, generic argument, and
/// lifetime parameter positions, unary dereference, generic structs,
/// visibility on impl methods, function pointer parameter types, and
/// one inline module whose body declarations must stay reachable
/// through the module item while the top level list keeps its own
/// items.
#[test]
fn round_two_syntax_forms_build_the_expected_tree() {
    let source = "\
module forms;\n\
use std.io;\n\
struct Holder<T> {\n\
    value: T,\n\
}\n\
impl<T: Copy> Holder<T> {\n\
    pub fn get(&self) -> T {\n\
        *(&self.value)\n\
    }\n\
}\n\
fn convert(input: i32, map: fn(i32) -> i32) -> i32 {\n\
    map(input)\n\
}\n\
fn first<'a>(left: &'a i32, right: &'a i32) -> &'a i32 {\n\
    left\n\
}\n\
fn borrow(text: &String<'_, SystemAllocator>) -> i32 {\n\
    let shared: &'a i32 = &0;\n\
    0\n\
}\n\
mod math {\n\
    pub fn double(value: i32) -> i32 {\n\
        value * 2\n\
    }\n\
}\n\
fn main() -> i32 {\n\
    let holder = Holder { value: 21 };\n\
    io::println(holder.get());\n\
    io::println(math::double(3));\n\
    0\n\
}\n";
    let (tree, interner, rendered) = parse_source("forms.iv", source);
    assert_eq!(rendered, "", "the source must parse without diagnostics");
    // Top level: use, struct, impl, three free functions, and the
    // inline module, in source order.
    let names: Vec<&str> = tree
        .items_arena
        .iter_list(tree.items)
        .map(|(_, item)| match item.kind {
            ItemKind::Fn(inner) => interner.resolve(inner.name.sym),
            ItemKind::Struct(inner) => interner.resolve(inner.name.sym),
            ItemKind::Impl(_) => Some("impl"),
            ItemKind::Use(_) => Some("use"),
            ItemKind::Module(_) => Some("mod"),
            _ => Some("other"),
        })
        .map(|name| name.unwrap_or(""))
        .collect();
    assert_eq!(
        names,
        vec![
            "use", "Holder", "impl", "convert", "first", "borrow", "mod", "main"
        ]
    );
    // The module body holds exactly its function, and the top level
    // list stays free of the body items.
    let mut module_names: Vec<&str> = Vec::new();
    for (_, item) in tree.items_arena.iter_list(tree.items) {
        if let ItemKind::Module(module) = item.kind {
            for (_, body_item) in tree.items_arena.iter_list(module.items) {
                if let ItemKind::Fn(inner) = body_item.kind {
                    module_names.push(interner.resolve(inner.name.sym).unwrap_or(""));
                }
            }
        }
    }
    assert_eq!(module_names, vec!["double"]);
    // The struct carries its generic parameter.
    for (_, item) in tree.items_arena.iter_list(tree.items) {
        if let ItemKind::Struct(inner) = item.kind {
            let params: Vec<&str> = tree
                .type_params
                .iter_list(inner.generics.types)
                .map(|(_, param)| interner.resolve(param.name.sym))
                .map(|name| name.unwrap_or(""))
                .collect();
            assert_eq!(params, vec!["T"]);
        }
    }
}

/// Broken round two forms report diagnostics and recover instead of
/// trapping the parser.
///
/// Every malformed input must report at least one diagnostic, return
/// no tree, and finish the parse, which exercises the recovery paths
/// of inline module bodies and of the dereference operand.
#[test]
fn malformed_round_two_forms_report_and_recover() {
    let sources = [
        "module x;\nmod m {\n    fn broken( {\n    }\n}\n",
        "module x;\nmod m {\n    mod n {\n    }\n}\n",
        "module x;\nmod m\n",
        "module x;\nmod m {\n    fn broken( {\n    fn ok() {}\n}\n",
        "module x;\nfn f() { let d = *; }\n",
        "module x;\nfn f() { let d = *2 *; }\n",
    ];
    for source in sources {
        let mut interner = Interner::new();
        let mut map = SourceMap::new();
        let mut diags = Diagnostics::new();
        let file = map
            .register("malformed.iv", source)
            .expect("test registration succeeds");
        let outcome = parse_file(file, source, &mut interner, &mut diags);
        assert!(outcome.is_err(), "the malformed input must yield no tree");
        assert!(
            diags.len() > 0,
            "the malformed input must record a diagnostic"
        );
    }
}
