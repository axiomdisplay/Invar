//! Scratch parse probe for planned test sources.

/// Parses every planned source and prints outcomes.
#[test]
fn scratch_parse_probe() {
    use invar_diagnostics::{Diagnostics, SourceMap};
    use invar_frontend::parser::parse_file;
    let mut interner = invar_arena::Interner::new();
    let mut sources = SourceMap::new();
    let cases = [
        "module app;\nfn main() { }\n",
        "module app;\nfn main() -> i32 { let x: i32 = 7; x }\n",
        "module app;\nfn main() { let x = 7; let y = 1.5; }\n",
        "module app;\nfn main() { let x: u8 = 300; }\n",
        "module app;\nfn main() { let c = true && false; let b = 1 & 2; }\n",
        "module app;\nfn main() { let x = 5; x = 6; x += 1; }\n",
        "module app;\nfn main() { let r = &mut x; let q = &y; let z = move w; }\n",
        "module app;\nstruct P { x: i32, y: i32 }\nfn main() { let p = P { x: 1, y: 2 }; let a = p.x; p.y = 3; }\n",
        "module app;\n#[derive(Copy)]\nstruct P { x: i32 }\nfn main() { let p = P { x: 1 }; let q = p; }\n",
        "module app;\nenum E { A, B(i32) }\nfn main() { let e = E::A; match e { E::A => 1, E::B(v) => v } }\n",
        "module app;\nfn main() { let t = (1, true); let a = t.0; }\n",
        "module app;\nfn main() { let a = [1, 2, 3]; let x = a[0]; for v in &a { } }\n",
        "module app;\nfn main() { loop { break; } while true { continue; } }\n",
        "module app;\nfn main() { loop { break 5; } }\n",
        "module app;\nfn main() -> i32 { return 3; }\n",
        "module app;\nfn f(x: i32) -> i32 { x + 1 }\nfn main() { let r = f(1); }\n",
        "module app;\ntrait Show { fn show(&self); }\nimpl Show for i32 { fn show(&self) { } }\nfn main() { 3.show(); }\n",
        "module app;\nstruct P { x: i32 }\nimpl P { fn poke(&mut self) { } fn make() -> P { P { x: 0 } } }\nfn main() { let mut p = P { x: 1 }; p.poke(); let q = P::make(); }\n",
        "module app;\ntrait Draw { fn draw(&self) -> i32; }\nfn use_it(d: &dyn Draw) { let r = d.draw(); }\nfn main() { }\n",
        "module app;\nfn main() { let s = \"hi\"; let b = b\"bytes\"; }\n",
        "module app;\nuse core.alloc.SystemAllocator;\nuse std.collections.Vec;\nfn main() { let a = SystemAllocator::new(); let mut v: Vec<i32, SystemAllocator> = Vec::new_in(&a); let r = v.try_push(1); let n = v.len(); }\n",
        "module app;\nuse std.io.println;\nfn main() { println(\"hello\"); }\n",
        "module app;\nfn main() { let x = 1 as u8; let f = 1.5 as f32; }\n",
        "module app;\nfn id<T>(x: T) -> T { x }\nfn main() { let a = id(3); let b = id(true); }\n",
        "module app;\nconst LIMIT: i32 = 7;\nfn main() { let x = LIMIT; }\n",
        "module app;\nfn main() { let x = nope; }\n",
        "module app;\nenum E { A, B }\nfn main() { let e = E::A; match e { E::A => 1 } }\n",
        "module app;\nfn main() { let x = 5; match move x { _ => 1 } }\n",
        "module app;\nfn f(x: bool) -> bool { if x { true } else { 1 } }\nfn main() { }\n",
        "module app;\nfn main() { let a: [i32; 3] = [1, 2, 3]; }\n",
        "module app;\nstruct S { x: i32 }\nfn f(s: S) -> S { return s; }\nfn main() { }\n",
        "module core.option;\npub enum Option<T> { Some(T), None }\n",
        "module app;\nuse core.option.Option;\nfn main() { let x = Option::Some(1); match x { Option::Some(v) => v, Option::None => 0 } }\n",
        "module core.result;\npub enum Result<T, E> { Ok(T), Err(E) }\n",
        "module core.fmt;\npub trait Display { fn fmt(&self); }\n",
        "module app;\nfn main() { let x = 3.checked_add(4); let y = 2.0.sqrt(); }\n",
        "module app;\nuse core.option.Option;\nuse core.result.Result;\nfn f() -> Result<i32, i32> { let a: Result<i32, i32> = Result::Ok(1); let v = a?; Result::Ok(v) }\nfn main() { }\n",
        "module app;\nfn main() { for x in 5 { } }\n",
        "module app;\nfn main() { if 1 { } }\n",
        "module app;\nimpl core.marker.Copy for i32 { }\nfn main() { }\n",
    ];
    let mut failures = 0;
    for (index, case) in cases.iter().enumerate() {
        let file = sources
            .register(&format!("t{index}.iv"), case)
            .expect("reg");
        let mut diags = Diagnostics::new();
        let outcome = parse_file(file, case, &mut interner, &mut diags);
        let rendered = {
            let mut out = String::new();
            diags.render(&sources, &mut out).expect("render");
            out
        };
        if outcome.is_err() || !rendered.is_empty() {
            failures += 1;
            std::eprintln!("case {index}: FAILED\n{rendered}");
        }
    }
    std::eprintln!("failures: {failures}");
    assert_eq!(failures, 0);
}

/// Temporary semantic smoke probe of the method call arm through the
/// real parser, resolver, and checker; deleted once the corpus cases
/// cover the same ground end to end.
#[test]
fn scratch_method_smoke() {
    let option_src = "\
module core.option;\n\
pub enum Option<T> { Some(T), None }\n";
    let result_src = "\
module core.result;\n\
pub enum Result<T, E> {\n\
    Ok(T),\n\
    Err(E),\n\
}\n";
    let smoke_src = "\
module smoke;\n\
use std::collections::Vec;\n\
use std::string::String;\n\
use core::option::Option;\n\
use core::alloc::SystemAllocator;\n\
struct Vec2 { x: f64, y: f64 }\n\
impl Vec2 {\n\
    fn magnitude(&self) -> f64 {\n\
        (self.x * self.x + self.y * self.y).sqrt()\n\
    }\n\
    fn translate(&mut self, dx: f64, dy: f64) {\n\
        self.x += dx;\n\
        self.y += dy;\n\
    }\n\
    fn into_components(self) -> (f64, f64) {\n\
        (self.x, self.y)\n\
    }\n\
}\n\
trait Area {\n\
    fn area(&self) -> i32;\n\
}\n\
struct Square { side: i32 }\n\
impl Area for Square {\n\
    fn area(&self) -> i32 {\n\
        self.side * self.side\n\
    }\n\
}\n\
fn use_vec(items: &mut Vec<i32, SystemAllocator>) -> i32 {\n\
    let pushed = items.try_push(7);\n\
    let reserved = items.try_reserve(4);\n\
    let found = items.get(0);\n\
    let opened = items.get(0).unwrap();\n\
    let count = items.len();\n\
    let tour = items.iter();\n\
    0\n\
}\n\
fn use_option() -> i32 {\n\
    let value = Option::Some(3).unwrap();\n\
    value\n\
}\n\
fn use_string(text: &mut String<SystemAllocator>) -> i32 {\n\
    let pushed = text.try_push_str(\" more\");\n\
    let count = text.len();\n\
    let view = text.as_str();\n\
    0\n\
}\n\
fn print_dynamic(shape: &dyn Area) -> i32 {\n\
    shape.area()\n\
}\n\
fn main() -> i32 {\n\
    let base: i32 = 7;\n\
    let sum = base.checked_add(4);\n\
    let wrapped = base.wrapping_add(1);\n\
    let saturated = base.saturating_sub(2);\n\
    let converted = base.checked_to(u64);\n\
    let literal = 3.checked_add(4);\n\
    let root = 2.0.sqrt();\n\
    let point = Vec2 { x: 3.0, y: 4.0 };\n\
    let m = point.magnitude();\n\
    let parts = (move point).into_components();\n\
    let mut mover = Vec2 { x: 1.0, y: 2.0 };\n\
    mover.translate(1.0, 1.0);\n\
    let values: [i32; 4] = [1, 2, 3, 4];\n\
    let tour = values.iter();\n\
    let square = Square { side: 7 };\n\
    let surface = square.area();\n\
    0\n\
}\n";
    let sources = [
        ("library/core/option.iv", option_src),
        ("library/core/result.iv", result_src),
        ("smoke.iv", smoke_src),
    ];
    let outcome = run_semantic_session(&sources);
    let rendered = outcome.1;
    assert!(
        outcome.0,
        "the smoke program must type-check clean:\n{rendered}"
    );
}

/// Temporary negative smoke probe of the method call rules; deleted
/// with the positive probe above.
#[test]
fn scratch_method_smoke_errors() {
    // The simplified prelude keeps the probe inside the syntax the
    // frontend of this slice parses; the library generic
    // implementation blocks arrive with a later frontend slice.
    let option_src = "module core.option;\npub enum Option<T> { Some(T), None }\n";
    let result_src = "module core.result;\npub enum Result<T, E> { Ok(T), Err(E) }\n";
    let smoke_src = "\
module smoke_bad;\n\
struct Token { count: i32 }\n\
impl Token {\n\
    fn consume(self) -> i32 {\n\
        self.count\n\
    }\n\
    fn poke(&mut self) {\n\
        self.count += 1;\n\
    }\n\
}\n\
fn main() -> i32 {\n\
    let base: i32 = 5;\n\
    let nothing = base.nope_method();\n\
    let token = Token { count: 1 };\n\
    let gone = token.consume();\n\
    let frozen = Token { count: 2 };\n\
    frozen.poke();\n\
    0\n\
}\n";
    let sources = [
        ("library/core/option.iv", option_src),
        ("library/core/result.iv", result_src),
        ("smoke_bad.iv", smoke_src),
    ];
    let outcome = run_semantic_session(&sources);
    let rendered = outcome.1;
    assert!(!outcome.0, "the negative program must fail:\n{rendered}");
    for code in ["IVE414", "IVE415", "IVE416"] {
        assert!(
            rendered.contains(code),
            "{code} must be reported:\n{rendered}"
        );
    }
}

/// Temporary control flow smoke probe of the match, loop, while, for,
/// and transfer arms through the real parser, resolver, and checker;
/// deleted once the corpus cases cover the same ground end to end.
#[test]
fn scratch_control_flow_smoke() {
    let option_src = "module core.option;\npub enum Option<T> { Some(T), None }\n";
    let result_src = "module core.result;\npub enum Result<T, E> { Ok(T), Err(E) }\n";
    let smoke_src = "\
module control;\n\
use core::option::Option;\n\
fn loop_value() -> i32 {\n\
    let mut count: i32 = 0;\n\
    let result = loop {\n\
        count = count + 1;\n\
        if count == 3 {\n\
            break count * 7;\n\
        }\n\
    };\n\
    result\n\
}\n\
fn while_total() -> i32 {\n\
    let mut total: i32 = 0;\n\
    let mut counter: i32 = 0;\n\
    while counter < 5 {\n\
        total = total + counter;\n\
        counter = counter + 1;\n\
    }\n\
    total\n\
}\n\
fn literal_match(code: i32) -> i32 {\n\
    match code {\n\
        0 => 10,\n\
        1 => 20,\n\
        _ => 30,\n\
    }\n\
}\n\
fn unit_loop() {\n\
    let mut steps: i32 = 0;\n\
    loop {\n\
        steps += 1;\n\
        if steps >= 3 {\n\
            break;\n\
        }\n\
    }\n\
}\n\
fn early(value: i32) -> i32 {\n\
    if value < 0 {\n\
        return 0;\n\
    }\n\
    value\n\
}\n\
fn lifted() -> Option<i32> {\n\
    let inner = Option::Some(5);\n\
    let value = inner?;\n\
    Option::Some(value + 1)\n\
}\n\
fn walk() {\n\
    let values: [i32; 4] = [1, 2, 3, 4];\n\
    for value in values.iter() {\n\
        let keep = value;\n\
    }\n\
}\n\
fn main() -> i32 {\n\
    0\n\
}\n";
    let sources = [
        ("library/core/option.iv", option_src),
        ("library/core/result.iv", result_src),
        ("smoke.iv", smoke_src),
    ];
    let outcome = run_semantic_session(&sources);
    let rendered = outcome.1;
    assert!(
        outcome.0,
        "the control flow program must type-check clean:\n{rendered}"
    );
}

/// Temporary negative control flow probe of the match and loop rules;
/// deleted with the positive probe above.
#[test]
fn scratch_control_flow_errors() {
    let option_src = "module core.option;\npub enum Option<T> { Some(T), None }\n";
    let result_src = "module core.result;\npub enum Result<T, E> { Ok(T), Err(E) }\n";
    // Rule 426 fires through a named binding of a plain enumeration:
    // the String payload construction of Message quiets its scrutinee
    // to the error type, so the probe consumes a Status binding.
    let smoke_src = "\
module control_bad;\n\
use core::option::Option;\n\
use std::string::String;\n\
use core::alloc::SystemAllocator;\n\
enum Status { Idle, Running, Finished }\n\
enum Message { Text(String<'_, SystemAllocator>), Empty }\n\
fn missing() -> i32 {\n\
    match Status::Idle {\n\
        Status::Idle => 0,\n\
        Status::Running => 1,\n\
    };\n\
    0\n\
}\n\
fn consumed() -> i32 {\n\
    let status = Status::Running;\n\
    match status {\n\
        Status::Idle => 0,\n\
        Status::Running => 1,\n\
        Status::Finished => 2,\n\
    };\n\
    0\n\
}\n\
fn clashing() -> i32 {\n\
    let wrong = loop {\n\
        break 1;\n\
        break 2.5;\n\
    };\n\
    wrong\n\
}\n\
fn valued() -> i32 {\n\
    while true {\n\
        break 5;\n\
    }\n\
    0\n\
}\n\
fn stray() -> i32 {\n\
    break;\n\
    0\n\
}\n\
fn plain() -> Option<i32> {\n\
    let value = 3;\n\
    value?\n\
}\n\
fn walked() -> i32 {\n\
    for value in 5 {\n\
        let keep = value;\n\
    }\n\
    0\n\
}\n\
fn main() -> i32 {\n\
    0\n\
}\n";
    let sources = [
        ("library/core/option.iv", option_src),
        ("library/core/result.iv", result_src),
        ("smoke_bad.iv", smoke_src),
    ];
    let outcome = run_semantic_session(&sources);
    let rendered = outcome.1;
    assert!(!outcome.0, "the negative program must fail:\n{rendered}");
    for code in [
        "IVE424", "IVE426", "IVE430", "IVE431", "IVE441", "IVE443", "IVE444",
    ] {
        assert!(
            rendered.contains(code),
            "{code} must be reported:\n{rendered}"
        );
    }
}

/// Runs one parse, resolve, and check session over the given sources.
///
/// Returns whether the session checked clean and the rendered
/// diagnostics of the run.
fn run_semantic_session(sources: &[(&str, &str)]) -> (bool, String) {
    use crate::builtins::BuiltinRegistry;
    use crate::resolve::{Program, finish_imports, resolve_file};
    use crate::typecheck::{FileStore, check_program};
    use invar_diagnostics::{Diagnostics, SourceMap};
    use invar_frontend::parser::parse_file;

    let mut interner = invar_arena::Interner::new();
    let mut map = SourceMap::new();
    let mut diags = Diagnostics::new();
    let registry = BuiltinRegistry::new().expect("registry builds");
    let mut program = Program::new().expect("program builds");
    let mut trees = Vec::new();
    let mut entry_module = None;
    for (name, source) in sources {
        let file = map.register(name, source).expect("register");
        let Ok(ast) = parse_file(file, source, &mut interner, &mut diags) else {
            let mut out = String::new();
            diags.render(&map, &mut out).expect("render");
            return (false, out);
        };
        let Ok(module) = resolve_file(&interner, &mut program, &registry, file, &ast, &mut diags)
        else {
            let mut out = String::new();
            diags.render(&map, &mut out).expect("render");
            return (false, out);
        };
        if entry_module.is_none() {
            entry_module = Some(module);
        }
        trees.push((ast, file));
    }
    if finish_imports(&interner, &mut program, &registry, &mut diags).is_err() {
        let mut out = String::new();
        diags.render(&map, &mut out).expect("render");
        return (false, out);
    }
    let entry = entry_module.unwrap_or_else(|| program.root_module());
    let files: Vec<(&invar_frontend::ast::AstOutput, invar_diagnostics::FileId)> =
        trees.iter().map(|(ast, file)| (ast, *file)).collect();
    let store = FileStore::new(&files, entry);
    let checked = check_program(&program, &registry, &store, &interner, &mut diags).is_ok();
    let mut out = String::new();
    diags.render(&map, &mut out).expect("render");
    (checked && out.is_empty(), out)
}
/// Verifies that an eligible `derive(Copy)` declaration checks clean.
#[test]
fn accepts_eligible_derive_copy() {
    let source = "\
module app;\n\
#[derive(Copy)]\n\
struct Point {\n\
    x: i32,\n\
    y: i32,\n\
}\n\
fn main() -> i32 {\n\
    let a = Point { x: 1, y: 2 };\n\
    let b = a;\n\
    a.x + b.y\n\
}\n";
    let sources = [("derive_ok.iv", source)];
    let outcome = run_semantic_session(&sources);
    assert!(outcome.0, "the eligible derive must check:\n{}", outcome.1);
}

/// Verifies rule 423: a `derive(Copy)` declaration on a struct with a
/// non `Copy` field is rejected and the message names the field type.
#[test]
fn rejects_ineligible_derive_copy() {
    let source = "\
module app;\n\
struct Inner {\n\
    value: i32,\n\
}\n\
#[derive(Copy)]\n\
struct Outer {\n\
    inner: Inner,\n\
}\n\
fn main() -> i32 { 0 }\n";
    let sources = [("derive_bad.iv", source)];
    let outcome = run_semantic_session(&sources);
    assert!(
        !outcome.0,
        "the ineligible derive must be rejected:\n{}",
        outcome.1
    );
    assert!(
        outcome.1.contains("IVE423"),
        "rule 423 must be reported:\n{}",
        outcome.1
    );
}
