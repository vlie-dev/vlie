// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The function each Kotlin operator expression calls by convention, and the
//! type the expression has. A gold dump shows an expression's type and not
//! the function it resolved to, so the selection is checked here.

use vlie_hir_queries::DefKind;
use vlie_salsa::{Db, SourceFile};
use vlie_test_mocks::TestDb;

/// What inference says of the last expression spelled `text` in `source`: the
/// function it calls, as the simple name of the class that declares it, the
/// file's facade for a top-level one, and its declaration as the source
/// writes it, which tells overloads apart, and the expression's type.
fn operator(source: &str, text: &str) -> (Option<String>, Option<String>) {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let end = source.rfind(text).expect("the expression") + text.len();
    // An expression's syntax holds the blanks before it.
    let spells =
        |range: std::ops::Range<usize>| range.end == end && source[range].trim_start() == text;
    let (func, expr) = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find_map(|func| {
            let hir = vlie_hir_queries::function_body(db, func);
            let (_, &expr) = hir.source_map.expr_sources().find(|(ptr, _)| {
                spells(
                    ptr.file_range(vlie_hir_queries::body_base_offset(db, func))
                        .into(),
                )
            })?;
            Some((func, expr))
        })
        .unwrap_or_else(|| panic!("`{text}` lowers to no expression"));
    let result = vlie_inference_bodies::inference(db, func);
    // The target of `a[i] += v` calls `get`, whose type it has, and `set`.
    let function = result
        .operator_resolutions_of(expr)
        .next()
        .or_else(|| result.call_resolutions.get(expr))
        .map(|def| {
            let DefKind::Function(called) = def.kind else {
                panic!("`{text}` calls no function");
            };
            let member = vlie_declaration_index::type_decl(db, called.owner)
                .member(db, called.index)
                .expect("a member");
            let location = member.source_location.expect("a declaration in the source");
            let declaration = declaration(db, file, location.ast_id.0);
            let owner = called.owner.fqn(db);
            let owner = owner.class_path.last().expect("a class name");
            format!("{owner}: {}", declaration.trim())
        });
    let ty = result.expr_types.get(expr).map(|ty| {
        let printer = vlie_inference_bodies::TypePrinter::new(db);
        printer.display_type(ty)
    });
    (function, ty)
}

/// The source of the declaration `ast_id` of `file`.
fn declaration(db: &dyn Db, file: SourceFile, ast_id: u32) -> String {
    let parse = vlie_parse_queries::queries::diet_cst(db, file);
    let root = vlie_parse_queries::SyntaxNode::new_root(parse.green().clone());
    let nodes = vlie_item_tree::declaration_nodes(&root, vlie_core::Language::Kotlin);
    nodes[ast_id as usize].to_string().trim().to_string()
}

/// The operators of `V`, each with a result of its own type, declared by
/// `declare` as a member or an extension.
fn source(members: bool, body: &str) -> String {
    let functions = [
        "plus(o: V): Sum = Sum()",
        "get(i: Int): Item = Item()",
        "set(i: Int, v: Item) {}",
        "set(i: Int, j: Int, v: Item) {}",
        "contains(i: Int): Boolean = true",
        "unaryMinus(): Neg = Neg()",
        "not(): Neg = Neg()",
        "compareTo(o: V): Int = 0",
        "inc(): V = this",
        "dec(): V = this",
        "rangeTo(o: V): Span = Span()",
        "timesAssign(o: V) {}",
        "minus(o: V): V = this",
    ];
    let declared: String = functions
        .iter()
        .map(|function| {
            if members {
                format!("    operator fun {function}\n")
            } else {
                format!("operator fun V.{function}\n")
            }
        })
        .collect();
    let (inside, outside) = if members {
        (declared.as_str(), "")
    } else {
        ("", declared.as_str())
    };
    format!(
        "package p\nclass Sum\nclass Item\nclass Neg\nclass Span\nclass V {{\n{inside}}}\n{outside}\
         fun f(a: V, b: V, item: Item) {{ var v = a; {body} }}\n"
    )
}

/// The function `text` calls where `declarations` are in scope and `a` and
/// `b` are of the types `parameters` gives them.
fn called(declarations: &str, parameters: &str, text: &str) -> Option<String> {
    let source = format!("package p\n{declarations}\nfun f({parameters}) {{ {text} }}\n");
    operator(&source, text).0
}

#[test]
fn an_operator_selects_its_convention_function_and_takes_its_result() {
    let cases = [
        ("a + b", "plus(o: V): Sum = Sum()", Some("Sum")),
        ("-a", "unaryMinus(): Neg = Neg()", Some("Neg")),
        ("!a", "not(): Neg = Neg()", Some("Neg")),
        ("a[1]", "get(i: Int): Item = Item()", Some("Item")),
        (
            "1 in a",
            "contains(i: Int): Boolean = true",
            Some("Boolean"),
        ),
        (
            "1 !in a",
            "contains(i: Int): Boolean = true",
            Some("Boolean"),
        ),
        ("a < b", "compareTo(o: V): Int = 0", Some("Boolean")),
        ("a > b", "compareTo(o: V): Int = 0", Some("Boolean")),
        ("a <= b", "compareTo(o: V): Int = 0", Some("Boolean")),
        ("a >= b", "compareTo(o: V): Int = 0", Some("Boolean")),
        ("a..b", "rangeTo(o: V): Span = Span()", Some("Span")),
        ("v++", "inc(): V = this", Some("V")),
        ("++v", "inc(): V = this", Some("V")),
        ("v--", "dec(): V = this", Some("V")),
        ("--v", "dec(): V = this", Some("V")),
        ("v *= b", "timesAssign(o: V) {}", None),
        ("v -= b", "minus(o: V): V = this", None),
    ];
    for (members, owner) in [
        (true, "V: operator fun "),
        (false, "File0Kt: operator fun V."),
    ] {
        for (text, function, ty) in cases {
            let (called, found) = operator(&source(members, text), text);
            assert_eq!(called, Some(format!("{owner}{function}")), "`{text}`");
            if let Some(ty) = ty {
                assert_eq!(found.as_deref(), Some(ty), "`{text}`");
            }
        }
    }
}

/// `a[i] = v` calls the `set` of its number of indices and reads nothing.
#[test]
fn an_indexed_assignment_selects_set_and_no_get() {
    let cases = [
        ("a[1] = item", "a[1]", "set(i: Int, v: Item) {}"),
        (
            "a[1, 2] = item",
            "a[1, 2]",
            "set(i: Int, j: Int, v: Item) {}",
        ),
    ];
    for (members, owner) in [
        (true, "V: operator fun "),
        (false, "File0Kt: operator fun V."),
    ] {
        for (assignment, target, function) in cases {
            let (called, _) = operator(&source(members, assignment), target);
            assert_eq!(called, Some(format!("{owner}{function}")), "`{assignment}`");
        }
    }
}

/// The value goes to the last parameter of `set`, whatever the ones before it
/// leave out or take.
#[test]
fn an_indexed_assignment_passes_its_value_to_the_last_parameter() {
    for (set, text, target) in [
        (
            "operator fun set(i: Int, x: String = \"\", v: Int) {}",
            "a[1] = 2",
            "a[1]",
        ),
        (
            "operator fun set(i: Int, vararg k: Int, v: String) {}",
            "a[1, 2, 3] = \"\"",
            "a[1, 2, 3]",
        ),
    ] {
        let source = format!("package p\nclass V {{ {set} }}\nfun f(a: V) {{ {text} }}\n");
        assert_eq!(
            operator(&source, target).0,
            Some(format!("V: {set}")),
            "`{text}`"
        );
    }
}

/// A member wins over an extension of the same name (Kotlin specification,
/// "Overload resolution"), and an overload by its operand's type.
#[test]
fn a_member_operator_wins_over_an_extension() {
    let declarations = "class V { operator fun compareTo(o: V): Int = 0 }\n\
                        operator fun V.compareTo(o: V): Int = 1\n\
                        operator fun V.compareTo(o: Int): Int = 1";
    let at = |text: &str| called(declarations, "a: V, b: V", text);
    let member = "V: operator fun compareTo(o: V): Int = 0";
    assert_eq!(at("a < b").as_deref(), Some(member));
    let extension = "File0Kt: operator fun V.compareTo(o: Int): Int = 1";
    assert_eq!(at("a < 1").as_deref(), Some(extension));
}

/// Neither a built-in operator, nor an unknown operand, nor an operand no
/// function takes selects anything.
#[test]
fn an_operator_with_no_convention_function_selects_none() {
    for (parameters, text) in [
        ("a: Int, b: Int", "a < b"),
        ("a: Int, b: Long", "a + b"),
        ("a: String, b: String", "a < b"),
        ("a: Char, b: Char", "a < b"),
        ("a: UInt, b: UInt", "a < b"),
        ("a: Missing, b: V", "a < b"),
        ("a: V, b: V", "a < b"),
        ("a: V, b: V", "a + b"),
    ] {
        assert_eq!(
            called("class V", parameters, text),
            None,
            "{parameters}: `{text}`"
        );
    }
}

/// The operator forms, each with the function of a class `V` it calls, whose
/// one parameter is of the type `P`.
const FORMS: [(&str, &str); 9] = [
    ("a + b", "plus(o: P): V = TODO()"),
    ("a..b", "rangeTo(o: P): V = TODO()"),
    ("a..<b", "rangeUntil(o: P): V = TODO()"),
    ("a[b]", "get(o: P): V = TODO()"),
    ("a[b, 1]", "get(o: P, i: Int): V = TODO()"),
    ("b in a", "contains(o: P): Boolean = true"),
    ("a < b", "compareTo(o: P): Int = 0"),
    ("a += b", "plusAssign(o: P) {}"),
    ("a -= b", "minusAssign(o: P) {}"),
];

/// Two applicable functions of one tier, neither the more specific, leave the
/// call ambiguous, and an extension that would take it is not looked at.
#[test]
fn an_ambiguous_operator_selects_none() {
    for (text, function) in FORMS {
        let overloads = format!(
            "    operator fun {}\n    operator fun {}\n",
            function.replace('P', "I"),
            function.replace('P', "J"),
        );
        let types = "interface I\ninterface J\nclass IJ : I, J\n";
        let member = format!("{types}class V {{\n{overloads}}}");
        let exact = format!("{member}\noperator fun V.{}", function.replace('P', "IJ"));
        let extensions = format!("{types}class V\n{}", overloads.replace("fun ", "fun V."));
        for declarations in [member, exact, extensions] {
            let found = called(&declarations, "a: V, b: IJ", text);
            assert_eq!(found, None, "`{text}` with\n{declarations}");
        }
    }
}

/// A function without `operator` is no candidate, whatever tier it is in, and
/// hides none that is one.
#[test]
fn an_operator_calls_no_ordinary_function() {
    for (text, function) in FORMS {
        let function = function.replace('P', "V");
        let ordinary = format!("class V {{ fun {function} }}");
        assert_eq!(called(&ordinary, "a: V, b: V", text), None, "`{text}`");
        let extension = format!("class V\nfun V.{function}");
        assert_eq!(called(&extension, "a: V, b: V", text), None, "`{text}`");
        let beside = format!("{ordinary}\noperator fun V.{function}");
        let expected = format!("File0Kt: operator fun V.{function}");
        assert_eq!(
            called(&beside, "a: V, b: V", text),
            Some(expected),
            "`{text}`"
        );
    }
}

/// An override is an operator when a function it overrides is.
#[test]
fn an_override_inherits_the_operator_modifier() {
    for (text, function) in FORMS {
        let function = function.replace('P', "V");
        let body = function
            .find(" = ")
            .or_else(|| function.find(" {"))
            .expect("a body");
        let signature = &function[..body];
        let declarations = format!(
            "interface Base {{ operator fun {signature} }}\n\
             class V : Base {{\n    override fun {function}\n}}"
        );
        let found = called(&declarations, "a: V, b: V", text);
        assert_eq!(
            found,
            Some(format!("V: override fun {function}")),
            "`{text}`"
        );
        let plain = declarations.replace("operator ", "");
        assert_eq!(called(&plain, "a: V, b: V", text), None, "`{text}`");
    }
}

/// An operand that the one function doesn't take, or that isn't known, calls
/// nothing, though a named call would recover to the function.
#[test]
fn an_operator_with_a_wrong_or_unknown_operand_selects_none() {
    for (text, function) in FORMS {
        let member = format!("class V {{ operator fun {} }}", function.replace('P', "V"));
        for operand in ["String", "Missing"] {
            let parameters = format!("a: V, b: {operand}");
            assert_eq!(
                called(&member, &parameters, text),
                None,
                "`{text}` with {operand}"
            );
        }
    }
    let set = "class V { operator fun set(i: Int, v: V) {}\n operator fun get(i: Int): V = this }";
    for value in ["String", "Missing"] {
        let source = format!("package p\n{set}\nfun f(a: V, b: {value}) {{ a[1] = b }}\n");
        assert_eq!(operator(&source, "a[1]").0, None, "`a[1] = b` with {value}");
    }
}

/// The value written back is what the operator returns: `get` gives an `A`,
/// `plus` and `inc` give a `B`, and the `set` that takes a `B` stores it.
#[test]
fn a_write_back_selects_set_by_the_operators_result() {
    let declarations = "package p\n\
        open class A { operator fun plus(i: Int): B = B()\n operator fun inc(): B = B() }\n\
        class B : A()\n\
        class Box<T> { operator fun plus(i: Int): Box<T> = this }\n\
        class Store {\n\
            operator fun get(i: Int): A = A()\n\
            operator fun set(i: Int, v: A) {}\n\
            operator fun set(i: Int, v: B) {}\n\
        }\n";
    for text in ["s[1] += 1", "s[1]++", "++s[1]"] {
        let source = format!("{declarations}fun f(s: Store) {{ {text} }}\n");
        let set = operator(&source, "s[1]").0;
        assert_eq!(
            set.as_deref(),
            Some("Store: operator fun set(i: Int, v: B) {}"),
            "`{text}`"
        );
    }
    // The type arguments of the receiver give the result its own.
    let source = format!(
        "{declarations}\
         class Boxes {{ operator fun get(i: Int): Box<String> = Box() }}\n\
         operator fun Boxes.set(i: Int, v: Box<Int>) {{}}\n\
         operator fun Boxes.set(i: Int, v: Box<String>) {{}}\n\
         fun f(s: Boxes) {{ s[1] += 1 }}\n"
    );
    let set = operator(&source, "s[1]").0;
    let expected = "File0Kt: operator fun Boxes.set(i: Int, v: Box<String>) {}";
    assert_eq!(set.as_deref(), Some(expected));
}

/// Where both operators of a compound assignment apply, a target that can't
/// be written takes the assignment operator, and any other is ambiguous.
#[test]
fn a_compound_assignment_reads_whether_its_target_can_be_written() {
    let both = "package p\n\
        class V { operator fun plus(o: V): V = this\n operator fun plusAssign(o: V) {} }\n";
    let assign = Some("V: operator fun plusAssign(o: V) {}".to_owned());
    for (body, text, expected) in [
        ("fun f(a: V, b: V) { a += b }", "a += b", &assign),
        ("fun f(b: V) { val v = b; v += b }", "v += b", &assign),
        ("fun f(b: V) { var v = b; v += b }", "v += b", &None),
        (
            "class C(val v: V)\nfun f(c: C, b: V) { c.v += b }",
            "c.v += b",
            &assign,
        ),
        (
            "class C(var v: V)\nfun f(c: C, b: V) { c.v += b }",
            "c.v += b",
            &None,
        ),
        (
            "class C { operator fun get(i: Int): V = V() }\nfun f(c: C, b: V) { c[1] += b }",
            "c[1] += b",
            &assign,
        ),
        ("fun f(v: V, b: Missing) { v += b }", "v += b", &None),
        ("fun f(v: Missing, b: V) { v += b }", "v += b", &None),
    ] {
        let source = format!("{both}{body}\n");
        assert_eq!(&operator(&source, text).0, expected, "`{body}`");
    }
}

/// A variable is smart cast to the type of the value written last, so its
/// operators are that type's.
#[test]
fn an_operator_reads_the_type_an_assignment_gives_its_operand() {
    let declarations = "package p\nopen class O\n\
                        class V : O() { operator fun inc(): V = this\n\
                        operator fun dec(): V = this\n\
                        operator fun plus(i: Int): V = this }\n";
    for (body, text) in [
        ("var a = O(); a = v; a++", "a++"),
        ("var a = O(); a = v; a++; a--; a = v; a + 1", "a + 1"),
        ("var a: V? = null; a = v; a++; a + 1", "a + 1"),
    ] {
        let source = format!("{declarations}fun f(v: V) {{ {body} }}\n");
        let function = operator(&source, text).0;
        assert!(function.is_some_and(|f| f.starts_with("V: ")), "`{body}`");
    }
}

/// The declarations of the functions recorded for the delegate expression
/// `text`.
fn delegate_calls(source: &str, text: &str) -> Vec<String> {
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let offset = source
        .find(text)
        .unwrap_or_else(|| panic!("no `{text}` in the source"));
    for func in vlie_hir_queries::file_functions(db, file) {
        let body = vlie_hir_queries::function_body(db, func);
        let Some(site) = body.source_map.convention_sites().iter().find(|site| {
            site.kind == vlie_hir_queries::ConventionSiteKind::Delegate
                && usize::from(
                    site.file_range(vlie_hir_queries::body_base_offset(db, func))
                        .start(),
                ) == offset
        }) else {
            continue;
        };
        return vlie_inference_bodies::inference(db, func)
            .operator_resolutions_of(site.expr)
            .map(|def| {
                let DefKind::Function(called) = def.kind else {
                    panic!("`{text}` calls no function");
                };
                let member = vlie_declaration_index::type_decl(db, called.owner)
                    .member(db, called.index)
                    .unwrap_or_else(|| panic!("`{text}` calls a missing member"));
                let location = member.source_location.expect("a declaration in the source");
                declaration(db, file, location.ast_id.0)
            })
            .collect();
    }
    panic!("no delegate at `{text}`");
}

/// REQ-9930: a delegated property records each accessor operator it calls,
/// and no function that lacks the modifier.
#[test]
fn a_delegated_property_records_its_accessor_operators() {
    let source = "class D {\n  \
        operator fun provideDelegate(t: Any?, p: Any) = this\n  \
        operator fun getValue(t: Any?, p: Any) = 1\n  \
        operator fun setValue(t: Any?, p: Any, v: Int) {}\n\
        }\n\
        class Plain { fun getValue(t: Any?, p: Any) = 1 }\n\
        fun f() {\n  var x by D()\n  val y by Plain()\n}\n";
    assert_eq!(
        delegate_calls(source, "by D"),
        [
            "operator fun provideDelegate(t: Any?, p: Any) = this",
            "operator fun getValue(t: Any?, p: Any) = 1",
            "operator fun setValue(t: Any?, p: Any, v: Int) {}",
        ]
    );
    assert_eq!(delegate_calls(source, "by Plain"), [] as [&str; 0]);
}

/// REQ-9930: the argument types choose the accessor among overloads, and one
/// that can't take them isn't called.
#[test]
fn a_delegated_property_selects_its_accessor_overload() {
    let source = "class Owner\n\
        class D {\n  \
        operator fun getValue(t: Any?, p: Any) = 1\n  \
        operator fun getValue(t: Owner, p: Any) = 2\n  \
        operator fun setValue(t: Any?, p: Any, v: Int) {}\n  \
        operator fun setValue(t: Any?, p: Any, v: String) {}\n\
        }\n\
        class Holder { val a by D() }\n\
        fun f() {\n  var b by D()\n}\n\
        class Other { var c: Int by D() }\n";
    assert_eq!(
        delegate_calls(source, "by D() }"),
        ["operator fun getValue(t: Any?, p: Any) = 1"]
    );
    assert_eq!(
        delegate_calls(source, "by D()\n}"),
        [
            "operator fun getValue(t: Any?, p: Any) = 1",
            "operator fun setValue(t: Any?, p: Any, v: Int) {}",
        ]
    );
    let owner = source
        .replace("class Holder", "class Owner2")
        .replace("class Owner\n", "open class Owner\n")
        .replace("class Owner2 {", "class Holder : Owner() {");
    assert_eq!(
        delegate_calls(&owner, "by D() }"),
        ["operator fun getValue(t: Owner, p: Any) = 2"]
    );
}

/// REQ-9930: a method without the modifier hides no extension operator.
#[test]
fn a_plain_method_hides_no_extension_accessor() {
    let source = "class D { fun getValue(t: Any?, p: Any) = 1 }\n\
        operator fun D.getValue(t: Any?, p: Any) = 2\n\
        fun f() {\n  val x by D()\n}\n";
    assert_eq!(
        delegate_calls(source, "by D()"),
        ["operator fun D.getValue(t: Any?, p: Any) = 2"]
    );
}

/// REQ-9930: the argument types choose among extension accessors too.
#[test]
fn a_delegated_property_selects_its_extension_accessor() {
    let source = "class Owner\nclass D\n\
        operator fun D.getValue(t: Any?, p: Any) = 1\n\
        operator fun D.getValue(t: Owner, p: Any) = 2\n\
        fun f() {\n  val x by D()\n}\n";
    assert_eq!(
        delegate_calls(source, "by D()"),
        ["operator fun D.getValue(t: Any?, p: Any) = 1"]
    );
}

/// What the last write in `kotlin`, whose target is spelled `target`, does to
/// a property of the Java class in `java`: the operator a compound assignment
/// selects, the setter it calls with that setter's class, and the codes its
/// body reports.
fn java_property_write(
    java: &str,
    kotlin: &str,
    target: &str,
) -> (
    Option<vlie_hir_queries::CompoundAssignOperator>,
    Option<String>,
    Vec<vlie_diagnostics::DiagnosticKind>,
) {
    let mut db = TestDb::new();
    let nullable = "package org.jetbrains.annotations;\npublic @interface Nullable {}\n";
    let annotation = "src/org/jetbrains/annotations/Nullable.java";
    db.add_file_at(annotation, nullable, vlie_salsa::Language::Java);
    // The test database has no JDK, and a getter whose type is unresolved
    // pairs with any setter.
    let integer = "package java.lang;\npublic final class Integer {}\n";
    db.add_file_at(
        "src/java/lang/Integer.java",
        integer,
        vlie_salsa::Language::Java,
    );
    db.add_file_at("src/p/J.java", java, vlie_salsa::Language::Java);
    let (file, _) = db.add_file_at("src/q/F.kt", kotlin, vlie_salsa::Language::Kotlin);
    db.seal_workspace();
    let db = db.db();
    let func = *vlie_hir_queries::file_functions(db, file)
        .last()
        .expect("a function");
    let body = vlie_hir_queries::function_body(db, func);
    let result = vlie_inference_bodies::inference(db, func);
    let operator = body
        .body
        .exprs
        .iter()
        .find_map(|(expr, _)| result.compound_assign_operator(expr));
    let setter = body.source_map.expr_sources().find_map(|(ptr, &expr)| {
        let range: std::ops::Range<usize> = ptr
            .file_range(vlie_hir_queries::body_base_offset(db, func))
            .into();
        let called = result.update_setter(expr)?;
        assert_eq!(kotlin[range].trim_start(), target);
        let DefKind::Function(called) = called.kind else {
            panic!("`{target}` calls no function");
        };
        let owner = called.owner.fqn(db);
        Some(owner.class_path.last().expect("a class name").to_string())
    });
    let codes = result.diagnostics.iter().map(|d| d.kind).collect();
    (operator, setter, codes)
}

/// Where both operators of a compound assignment apply, the property of a
/// Java getter takes the assignment operator when no setter is paired with
/// it, and is ambiguous when one is.
#[test]
fn a_compound_assignment_reads_whether_a_java_property_has_a_setter() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_hir_queries::CompoundAssignOperator;

    let java = "package p;\npublic class J {\n\
        public static class V { public V plus(V o) { return o; } public void plusAssign(V o) {} }\n\
        public V getFixed() { return null; }\n\
        public V getOpen() { return null; }\n\
        public void setOpen(V v) {}\n}\n";
    let write = |target: &str| {
        let kotlin = format!("package q\nimport p.J\nfun f(j: J, b: J.V) {{ {target} += b }}\n");
        java_property_write(java, &kotlin, target)
    };
    assert_eq!(
        write("j.fixed"),
        (Some(CompoundAssignOperator::Assign), None, vec![])
    );
    let (operator, _, codes) = write("j.open");
    assert_eq!(operator, None);
    assert_eq!(codes, [DiagnosticKind::KOverloadResolutionAmbiguity]);
}

/// A Java method that takes an `int` doesn't override one that takes an
/// `Integer`, so the class has both setters, and the write calls the one
/// whose parameter holds the null that the getter can return.
#[test]
fn a_java_setter_of_a_primitive_leaves_the_inherited_one_of_its_box() {
    let java = "package p;\nimport org.jetbrains.annotations.Nullable;\npublic class J {\n\
        public static class Base {\n\
            @Nullable public Integer getCount() { return null; }\n\
            public void setCount(Integer c) {}\n\
        }\n\
        public static class Sub extends Base { public void setCount(int c) {} }\n}\n";
    let kotlin = "package q\nimport p.J\nfun f(s: J.Sub) { s.count += 1 }\n";
    let (_, setter, _) = java_property_write(java, kotlin, "s.count");
    assert_eq!(setter.as_deref(), Some("Base"));
}

/// The same holds for a call by name: the inherited method that takes an
/// `Integer` stays a member, so a nullable argument has a method to go to.
#[test]
fn a_java_method_of_a_primitive_leaves_the_inherited_one_of_its_box() {
    let mut db = TestDb::new();
    let java = "package p;\npublic class J {\n\
        public static class Base { public void put(Integer c) {} }\n\
        public static class Sub extends Base { public void put(int c) {} }\n}\n";
    let kotlin = "package q\nimport p.J\nfun f(s: J.Sub, c: Int?) { s.put(c) }\n";
    db.add_file_at("src/p/J.java", java, vlie_salsa::Language::Java);
    let (file, _) = db.add_file_at("src/q/Put.kt", kotlin, vlie_salsa::Language::Kotlin);
    db.seal_workspace();
    let db = db.db();
    let func = *vlie_hir_queries::file_functions(db, file)
        .last()
        .expect("a function");
    let codes: Vec<_> = vlie_inference_bodies::inference(db, func)
        .diagnostics
        .iter()
        .map(|d| d.kind)
        .collect();
    assert_eq!(codes, []);
}

/// A Java static field is not a member of an instance receiver, so reading
/// `red` through an explicit or implicit instance receiver reads `getRed()`.
#[test]
fn java_static_field_does_not_shadow_synthetic_property() {
    let mut db = TestDb::new();
    let java = "package p;\npublic class Swatch {\n\
        public static final Swatch red = new Swatch();\n\
        public int getRed() { return 0; }\n}\n";
    let kotlin = "package q\nimport p.Swatch\n\
        fun Swatch.blend(background: Swatch): Int = background.red + red\n";
    db.add_file_at("src/p/Swatch.java", java, vlie_salsa::Language::Java);
    let (file, _) = db.add_file_at("src/q/Blend.kt", kotlin, vlie_salsa::Language::Kotlin);
    db.seal_workspace();
    let db = db.db();
    let func = *vlie_hir_queries::file_functions(db, file)
        .last()
        .expect("a function");
    let result = vlie_inference_bodies::inference(db, func);
    let codes: Vec<_> = result.diagnostics.iter().map(|d| d.kind).collect();
    assert_eq!(
        codes,
        vec![],
        "instance reads of `red` should select `getRed(): Int`, not static field `Swatch.red`"
    );
}
