// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_analysis_symbols::navigation::{delegation_symbol_at, lookup_symbols, name_at, symbol_at};
use vlie_test_mocks::TestDb;

/// The keyword of a constructor invocation leads to its constructor,
/// whatever stands before it, and the keyword of a method call doesn't.
#[test]
fn the_keyword_of_a_constructor_invocation_names_its_constructor() {
    for (call, constructor) in [
        ("this(1);", Some("Sub(int n)")),
        ("<String>this(1);", Some("Sub(int n)")),
        ("outer.super(1);", Some("In(int n)")),
        ("outer.<String>super(1);", Some("In(int n)")),
        ("this.<String>m(1);", None),
        ("super.<String>m(1);", None),
    ] {
        let text = format!(
            "class Outer {{ class In {{ <T> In(int n) {{}} <T> void m(int n) {{}} }} }}\n\
                 class Sub extends Outer.In {{\n    \
                 <T> Sub(int n) {{ new Outer().super(n); }}\n    \
                 Sub(Outer outer) {{ {call} }}\n}}",
        );
        check(&text, call, constructor);
    }
    for call in ["super(1);", "<String>super(1);"] {
        let text = format!(
            "class Base {{ <T> Base(int n) {{}} Base() {{}} }}\n\
                 class Sub extends Base {{ Sub() {{ {call} }} }}",
        );
        check(&text, call, Some("Base(int n)"));
    }
}

fn check(text: &str, call: &str, constructor: Option<&str>) {
    let (mut db, file) = TestDb::single_java(text);
    db.seal_workspace();
    let db = db.db();
    let offset = |needle: &str| TextSize::try_from(text.find(needle).unwrap()).unwrap();
    let keyword = if call.contains("super") {
        "super"
    } else {
        "this"
    };
    let at = offset(call) + TextSize::try_from(call.find(keyword).unwrap()).unwrap();
    let expected = constructor.map(|needle| symbol_at(db, file, offset(needle)).unwrap());
    assert!(delegation_symbol_at(db, file, at) == expected, "{call}");
    let definitions: Vec<_> = expected.into_iter().collect();
    assert!(lookup_symbols(db, file, at, true) == definitions, "{call}");
    let name = name_at(db, file, at).map(|range| &text[range]);
    assert_eq!(name, constructor.map(|_| keyword), "{call}");
}
