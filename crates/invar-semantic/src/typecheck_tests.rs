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
