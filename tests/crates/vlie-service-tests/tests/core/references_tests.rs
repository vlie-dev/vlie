// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::prelude::*;
    use rowan::TextSize;
    use vlie_salsa::TestDb;

    use vlie_service::references::*;
    use vlie_service::symbol_at;

    pub(super) fn at(text: &str, needle: &str, nth: usize) -> TextSize {
        TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
    }

    /// The references to the symbol at the `nth` match of `needle`, as
    /// `(file, start, kind)`.
    pub(super) fn refs(
        db: &TestDb,
        file: SourceFile,
        text: &str,
        needle: &str,
        nth: usize,
        declaration: bool,
    ) -> Vec<(FileId, TextSize, ReferenceKind)> {
        let symbol = symbol_at(db.db(), file, at(text, needle, nth)).unwrap();
        find_references(db.db(), &symbol, declaration)
            .into_iter()
            .map(|r| (r.file, r.range.start(), r.kind))
            .collect()
    }

    #[test]
    fn a_method_is_found_at_its_calls_across_files() {
        let lib =
            "package p;\npublic class Lib { public static int twice(int v) { return v * 2; } }";
        let user =
            "package q;\nimport p.Lib;\nclass User { int f() { return Lib.twice(Lib.twice(1)); } }";
        let mut db = TestDb::new();
        let (lib_file, lib_id) = db.add_java(lib);
        let (_, user_id) = db.add_java(user);
        db.seal_workspace();
        assert_eq!(
            refs(&db, lib_file, lib, "twice", 0, true),
            [
                (lib_id, at(lib, "twice", 0), ReferenceKind::Declaration),
                (user_id, at(user, "twice", 0), ReferenceKind::Read),
                (user_id, at(user, "twice", 1), ReferenceKind::Read),
            ]
        );
    }

    /// The label and the annotation of a trailing lambda don't hide the name
    /// of the function that takes it.
    #[test]
    fn a_call_with_a_labeled_trailing_lambda_is_found() {
        let source = "fun f(a: Int, b: () -> Unit) {}\n\
                      fun g() { f(1) label@{ } }\n\
                      fun h() { f(2) @Suppress(\"x\") { } }";
        let mut db = TestDb::new();
        let (file, id) = db.add_kotlin(source);
        db.seal_workspace();
        assert_eq!(
            refs(&db, file, source, "f(", 0, false),
            [
                (id, at(source, "f(1)", 0), ReferenceKind::Read),
                (id, at(source, "f(2)", 0), ReferenceKind::Read),
            ]
        );
    }

    /// Two compilation views of one source file report an aliased use once.
    #[test]
    fn an_aliased_use_two_views_report_is_found_once() {
        let lib = "package p\nfun pad(a: Int) = a";
        let user = "package q\nimport p.pad as fill\nfun g() = fill(1)";
        let mut db = TestDb::new();
        let (file, _) = db.add_kotlin(lib);
        let (_, main) = db.add_file_at("/w/src/q/User.kt", user, vlie_salsa::Language::Kotlin);
        db.add_file_at("/w/src/q/User.kt", user, vlie_salsa::Language::Kotlin);
        db.seal_workspace();
        let symbol = symbol_at(db.db(), file, at(lib, "pad", 0)).unwrap();
        let found = aliased_references(db.db(), &symbol);
        let start = at(user, "fill", 1);
        assert_eq!(found, [(main, TextRange::at(start, 4.into()))]);
    }

    /// The import spells the name, so it is a reference. The uses of the
    /// alias aren't.
    #[test]
    fn a_use_by_an_import_alias_is_found_apart() {
        let lib = "package p\nfun pad(a: Int) = a";
        let user = "package q\nimport p.pad as fill\nfun g() = fill(fill(1))\nval h = ::fill";
        let mut db = TestDb::new();
        let (file, _) = db.add_kotlin(lib);
        let (_, user_id) = db.add_kotlin(user);
        db.seal_workspace();
        let symbol = symbol_at(db.db(), file, at(lib, "pad", 0)).unwrap();
        assert_eq!(
            refs(&db, file, lib, "pad", 0, false),
            [(user_id, at(user, "pad", 0), ReferenceKind::Import)]
        );
        let starts: Vec<_> = aliased_references(db.db(), &symbol)
            .into_iter()
            .map(|(file, range)| (file, range.start()))
            .collect();
        assert_eq!(
            starts,
            [1, 2, 3].map(|nth| (user_id, at(user, "fill", nth)))
        );
    }

    #[test]
    fn a_class_is_found_in_types_imports_and_qualifiers() {
        let lib = "package p;\npublic class Box { public static Box make() { return new Box(); } }";
        let user = "package q;\nimport p.Box;\nclass User { Box field; Object f() { Box b = Box.make(); return b; } }";
        let mut db = TestDb::new();
        let (lib_file, lib_id) = db.add_java(lib);
        let (_, user_id) = db.add_java(user);
        db.seal_workspace();
        let found = refs(&db, lib_file, lib, "Box", 0, false);
        let in_user: Vec<_> = found
            .iter()
            .filter(|(f, _, _)| *f == user_id)
            .map(|&(_, start, kind)| (start, kind))
            .collect();
        assert_eq!(
            in_user,
            [
                (at(user, "Box", 0), ReferenceKind::Import),
                (at(user, "Box", 1), ReferenceKind::TypeRef),
                (at(user, "Box", 2), ReferenceKind::TypeRef),
                (at(user, "Box", 3), ReferenceKind::Read),
            ]
        );
        // `Box make()` and `new Box()` in the declaring file.
        assert_eq!(found.iter().filter(|(f, _, _)| *f == lib_id).count(), 2);
    }

    /// A module declaration names the services it uses and the classes that
    /// provide them.
    #[test]
    fn a_class_is_found_in_module_directives() {
        let mut db = TestDb::new();
        let text = "package p;\npublic class A {}\n";
        let (class, _) = db.add_file_at("p/A.java", text, vlie_salsa::Language::Java);
        let module = "module m {\n    uses p.A;\n    provides p.A with p.A;\n}\n";
        let (_, id) = db.add_file_at("module-info.java", module, vlie_salsa::Language::Java);
        db.seal_workspace();
        let symbol = vlie_service::navigation::symbol_at(db.db(), class, at(text, "A", 0)).unwrap();
        let found = find_references(db.db(), &symbol, false);
        assert_eq!(
            found
                .iter()
                .map(|r| (r.file, &module[..usize::from(r.range.start())], r.kind))
                .collect::<Vec<_>>(),
            [
                "module m {\n    uses p.",
                "module m {\n    uses p.A;\n    provides p.",
                "module m {\n    uses p.A;\n    provides p.A with p.",
            ]
            .map(|before| (id, before, ReferenceKind::TypeRef))
        );
    }

    /// SPC-0290: an import that names an inherited static through a subclass is
    /// a use of it (JLS 7.5.3).
    #[test]
    fn a_static_is_found_at_the_import_of_a_subclass() {
        let above = "package p; public class A { public static void bar() {} }";
        let java = "import static p.B.bar; class C { void f() { bar(); } }";
        let kotlin = "import p.B.bar\nfun f() = bar()";
        let mut db = TestDb::new();
        let (file, _) = db.add_java(above);
        db.add_java("package p; public class B extends A {}");
        let (_, java_id) = db.add_java(java);
        let (_, kotlin_id) = db.add_kotlin(kotlin);
        db.seal_workspace();
        let symbol = symbol_at(db.db(), file, at(above, "bar", 0)).unwrap();
        let found: Vec<_> = find_references(db.db(), &symbol, false)
            .into_iter()
            .map(|r| (r.file, r.range.start()))
            .collect();
        assert_eq!(
            found,
            [
                (java_id, at(java, "bar", 0)),
                (java_id, at(java, "bar", 1)),
                (kotlin_id, at(kotlin, "bar", 0)),
                (kotlin_id, at(kotlin, "bar", 1)),
            ]
        );
    }

    #[test]
    fn a_method_is_found_through_its_overrides() {
        let text = "class Base { void run() {} }\nclass Sub extends Base { void run() {} }\n\
                    class User { void f(Base b, Sub s) { b.run(); s.run(); } }";
        let mut db = TestDb::new();
        let (file, id) = db.add_java(text);
        db.seal_workspace();
        let calls = [
            (id, at(text, "run", 2), ReferenceKind::Read),
            (id, at(text, "run", 3), ReferenceKind::Read),
        ];
        // From the overridden method and from the override alike.
        assert_eq!(refs(&db, file, text, "run", 0, false), calls);
        assert_eq!(refs(&db, file, text, "run", 1, false), calls);
    }

    /// A call through the enum can run the method of any constant's body.
    #[test]
    fn a_method_is_found_through_the_bodies_of_enum_constants() {
        let java = "enum E { A { void run() {} }; abstract void run(); }\n\
                    class User { void f(E e) { e.run(); } }";
        let kotlin = "enum class E { A { override fun run() {} }; abstract fun run() }\n\
                      fun f(e: E) { e.run() }";
        for (text, language) in [
            (java, vlie_salsa::Language::Java),
            (kotlin, vlie_salsa::Language::Kotlin),
        ] {
            let mut db = TestDb::new();
            let (file, id) = db.add_file_lang(text, language);
            db.seal_workspace();
            for declaration in [0, 1] {
                assert_eq!(
                    refs(&db, file, text, "run", declaration, false),
                    [(id, at(text, "run", 2), ReferenceKind::Read)],
                    "{text} #{declaration}"
                );
            }
        }
    }

    #[test]
    fn a_private_member_is_searched_in_its_file_only() {
        let a = "class A { private int secret; int get() { return secret; } }";
        let b = "class B { int secret; int get() { return secret; } }";
        let mut db = TestDb::new();
        let (a_file, a_id) = db.add_java(a);
        db.add_java(b);
        db.seal_workspace();
        let symbol = symbol_at(db.db(), a_file, at(a, "secret", 0)).unwrap();
        assert_eq!(candidate_files(db.db(), &symbol), [a_id]);
        assert_eq!(
            refs(&db, a_file, a, "secret", 1, false),
            [(a_id, at(a, "secret", 1), ReferenceKind::Read)]
        );
    }

    #[test]
    fn members_of_anonymous_and_local_classes_search_only_their_own_file() {
        let java = "class A { void use() { var obj = new Object() { public void marker() {} }; obj.marker(); class Local { public void marker() {} } new Local().marker(); } }";
        let kotlin = "fun use() { val obj = object { fun marker() {} }; obj.marker(); class Local { fun marker() {} }; Local().marker() }";
        for (text, kotlin_file) in [(java, false), (kotlin, true)] {
            let mut db = TestDb::new();
            let (file, id) = if kotlin_file {
                db.add_kotlin(text)
            } else {
                db.add_java(text)
            };
            db.add_java("class Other { public void marker() {} void use() { marker(); } }");
            db.seal_workspace();
            for call in [1, 3] {
                let symbol = symbol_at(db.db(), file, at(text, "marker", call))
                    .unwrap_or_else(|| panic!("unresolved call {call}: {text}"));
                assert_eq!(candidate_files(db.db(), &symbol), [id], "{text}");
                assert_eq!(
                    refs(&db, file, text, "marker", call, false),
                    [(id, at(text, "marker", call), ReferenceKind::Read)],
                    "{text}"
                );
            }
        }
    }

    /// REQ-6047: a file outside the workspace, as an editor opens one with
    /// no workspace root, still names its own members, so a rename of one
    /// edits every use, in Java and Kotlin.
    #[test]
    fn a_file_outside_the_workspace_is_searched_for_its_own_members() {
        let java = "class Solo { void f() { g(); } void g() {} }";
        let kotlin = "class Solo { fun f() { g() }\n fun g() {} }";
        for (text, kotlin_file) in [(java, false), (kotlin, true)] {
            let mut db = TestDb::new();
            let (file, id) = if kotlin_file {
                db.add_kotlin(text)
            } else {
                db.add_java(text)
            };
            assert!(db.db().workspace().is_none());
            assert_eq!(
                refs(&db, file, text, "g", 1, true),
                [
                    (id, at(text, "g", 0), ReferenceKind::Read),
                    (id, at(text, "g", 1), ReferenceKind::Declaration),
                ],
                "{text}"
            );
        }
    }

    /// REQ-9930: a Kotlin operator calls a function without spelling its
    /// name, so the operator is the reference, and an operand that spells the
    /// name of another declaration isn't one.
    #[test]
    fn an_operator_and_no_operand_references_the_function_it_calls() {
        let text = "class Money(val n: Int) { operator fun plus(o: Money): Money = o\n\
                    operator fun get(i: Int): Money = this\n\
                    operator fun contains(i: Int): Boolean = true\n\
                    operator fun unaryMinus(): Money = this\n\
                    operator fun invoke(): Money = this }\n\
                    class H(val plus: Money, val get: Int, val contains: Money, \
                    val unaryMinus: Money, val invoke: Money, val v: Money)\n\
                    fun f(a: Money, h: H) { a + h.plus\n a[h.get]\n h.get in h.contains\n\
                    -h.unaryMinus\n h.invoke.n\n\
                    when (1) { in h.contains -> {} }\n\
                    a.plus(a) }\n\
                    fun g(plus: Money, a: Money) { a + plus }";
        let mut db = TestDb::new();
        let (file, id) = db.add_kotlin(text);
        db.seal_workspace();
        assert_eq!(
            refs(&db, file, text, "plus", 0, false),
            [
                (id, at(text, "+ h.plus", 0), ReferenceKind::Operator),
                (id, at(text, "plus(a)", 0), ReferenceKind::Read),
                (id, at(text, "+ plus", 0), ReferenceKind::Operator),
            ]
        );
        for (name, operators) in [
            ("get(i", &["[h.get]"][..]),
            ("contains(i", &["in h.contains\n", "in h.contains ->"]),
            ("unaryMinus()", &["-h.unaryMinus"]),
            ("invoke()", &[]),
        ] {
            let expected: Vec<_> = operators
                .iter()
                .map(|operator| (id, at(text, operator, 0), ReferenceKind::Operator))
                .collect();
            assert_eq!(refs(&db, file, text, name, 0, false), expected, "{name}");
        }
        // The operand's name still leads to the property it reads.
        assert_eq!(
            refs(&db, file, text, "plus: Money, val", 0, false),
            [(id, at(text, "plus\n", 0), ReferenceKind::Read)]
        );
        assert_eq!(
            definition_at(&db, file, text, "plus }", 0),
            Some(at(text, "plus: Money, a", 0))
        );
    }

    /// REQ-9930, REQ-9929: each operator is a reference of the function it
    /// calls, a member or an extension, and go to definition, references,
    /// hover and highlights at the start of the range it reports lead to that
    /// function, also where an operand touches the operator.
    #[test]
    fn every_operator_form_references_its_function() {
        let functions = [
            ("plus(o: V): V = this", &["+ b"][..]),
            ("unaryMinus(): V = this", &["-a"]),
            ("not(): V = this", &["!a"]),
            ("contains(i: Int): Boolean = true", &["in a", "in b"]),
            ("compareTo(o: V): Int = 0", &["< b", ">= b"]),
            ("rangeTo(o: V): V = this", &[".. b"]),
            ("rangeUntil(o: V): V = this", &["..< b"]),
            ("inc(): V = this", &["++\n", "++v"]),
            ("dec(): V = this", &["--\n"]),
            ("timesAssign(o: V) {}", &["*= b"]),
            ("minus(o: V): V = this", &["-= b"]),
            ("get(i: Int): V = this", &["[1]\n"]),
            ("set(i: Int, o: V) {}", &["[2] = b"]),
        ];
        let uses = "fun f(a: V, b: V) { var v = a\n a + b\n -a\n !a\n 1 in a\n 1 !in b\n \
                    a < b\n a >= b\n a .. b\n a ..< b\n v++\n ++v\n v--\n v *= b\n v -= b\n \
                    a[1]\n a[2] = b\n }\n";
        let compact = "fun f(a: V, b: V) { var v = a\n a+b\n -a\n !a\n 1 in a\n 1 !in b\n \
                       a<b\n a>=b\n a..b\n a..<b\n v++\n ++v\n v--\n v*=b\n v-=b\n \
                       a[1]\n a[2]=b\n }\n";
        for (member, spaced) in [(true, true), (true, false), (false, true), (false, false)] {
            let uses = if spaced { uses } else { compact };
            let declared: String = functions
                .iter()
                .map(|(function, _)| {
                    let receiver = if member { "" } else { "V." };
                    format!("operator fun {receiver}{function}\n")
                })
                .collect();
            let text = if member {
                format!("package p\nclass V {{\n{declared}}}\n{uses}")
            } else {
                format!("package p\nclass V\n{declared}{uses}")
            };
            let mut db = TestDb::new();
            let (file, id) = db.add_kotlin(&text);
            db.seal_workspace();
            let body = text.find("fun f(").unwrap();
            for (function, operators) in functions {
                let expected: Vec<_> = operators
                    .iter()
                    .map(|operator| {
                        let written = if spaced || operator.contains("in ") {
                            (*operator).to_owned()
                        } else {
                            operator.replace(' ', "")
                        };
                        let start = body + text[body..].find(&written).unwrap();
                        (id, TextSize::from(start as u32), ReferenceKind::Operator)
                    })
                    .collect();
                assert_eq!(
                    refs(&db, file, &text, function, 0, false),
                    expected,
                    "{function}"
                );
                let declaration = at(&text, function, 0);
                for &(_, offset, _) in &expected {
                    let symbol = symbol_at(db.db(), file, offset).unwrap();
                    let from_operator: Vec<_> = find_references(db.db(), &symbol, false)
                        .into_iter()
                        .map(|r| (r.file, r.range.start(), r.kind))
                        .collect();
                    assert_eq!(from_operator, expected, "{function}");
                    let found = vlie_service::definition(db.db(), file, offset);
                    let [vlie_service::Destination::Workspace(target)] = &found[..] else {
                        panic!("{function}: {found:?}");
                    };
                    assert_eq!(target.focus_range.start(), declaration, "{function}");
                    assert!(vlie_service::hover(db.db(), file, offset).is_some(), "{function}");
                    let highlighted = vlie_service::highlights(
                        db.db(),
                        &vlie_service::document::SyntaxDocument::File(file),
                        offset,
                    );
                    assert_eq!(highlighted.len(), operators.len() + 1, "{function}");
                    assert!(highlighted.iter().any(|range| range.start() == offset));
                }
            }
        }
    }

    /// REQ-9930: `a[i] += v` and `a[i]++` read by `get` and write by `set`,
    /// so the bracket is a use of both, and a compound assignment that
    /// changes the element in place calls no `set`.
    #[test]
    fn an_indexed_update_references_get_and_set() {
        let text = "class V { operator fun plus(o: V) = o\n operator fun inc() = this\n operator fun minusAssign(o: V) {} }\n\
                    class C { operator fun get(i: Int): V = V()\n operator fun set(i: Int, v: V) {}\n }\n\
                    fun f(c: C, v: V) { c[1] += v\n c[2]++\n c[3] -= v }";
        let mut db = TestDb::new();
        let (file, id) = db.add_kotlin(text);
        db.seal_workspace();
        let brackets = |needles: &[&str]| -> Vec<_> {
            needles
                .iter()
                .map(|needle| (id, at(text, needle, 0), ReferenceKind::Operator))
                .collect()
        };
        assert_eq!(
            refs(&db, file, text, "get", 0, false),
            brackets(&["[1]", "[2]", "[3]"])
        );
        assert_eq!(
            refs(&db, file, text, "set", 0, false),
            brackets(&["[1]", "[2]"])
        );
    }

    /// REQ-1315: a file that calls a function only by its operator spells
    /// the function nowhere, and a search still reads it.
    #[test]
    fn a_file_that_only_writes_the_operator_is_searched() {
        let library = "package p\nclass V\noperator fun V.plus(o: V): V = o\n";
        let user = "package q\nimport p.*\nfun f(a: V, b: V) = a + b\n";
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("/w/p/V.kt", library, vlie_salsa::Language::Kotlin);
        let (_, id) = db.add_file_at("/w/q/U.kt", user, vlie_salsa::Language::Kotlin);
        db.seal_workspace();
        assert_eq!(
            refs(&db, file, library, "plus", 0, false),
            [(id, at(user, "+", 0), ReferenceKind::Operator)]
        );
    }

    /// REQ-7431: a search reads only the files whose word filter accepts
    /// the name, so a file that never spells it resolves nothing.
    #[test]
    fn a_search_skips_files_whose_filter_rejects_the_name() {
        let lib = "package p;\npublic class Lib { public static int twice(int v) { return v; } }";
        let user = "package q;\nclass User { int f() { return p.Lib.twice(1); } }";
        let other = "package q;\nclass Other { int g() { return 1; } }";
        let mut db = TestDb::new();
        let (lib_file, _) = db.add_java(lib);
        let (user_file, _) = db.add_java(user);
        let (other_file, _) = db.add_java(other);
        db.seal_workspace();
        let names = [SmolStr::new("twice")];
        assert!(may_spell(db.db(), user_file, &names));
        assert!(!may_spell(db.db(), other_file, &names));
        assert_eq!(refs(&db, lib_file, lib, "twice", 0, false).len(), 1);
    }

    /// #757: find references on a constructor finds the `new` expressions
    /// that call it, and not those that call its overload; incoming calls
    /// list the caller.
    #[test]
    fn a_constructor_is_found_at_the_new_expressions_that_call_it() {
        let text = "class P { P(int x) {} P(int x, int y) {} }\nclass A { P f() { return new P(1, 2); } P g() { return new P(3); } }";
        let mut db = TestDb::new();
        let (file, id) = db.add_java(text);
        db.seal_workspace();
        assert_eq!(
            refs(&db, file, text, "P(int x, int y)", 0, false),
            [(id, at(text, "P(1, 2)", 0), ReferenceKind::Read)]
        );
        let two = symbol_at(db.db(), file, at(text, "P(int x, int y)", 0)).unwrap();
        let callers: Vec<String> = vlie_service::incoming_calls(db.db(), &two)
            .into_iter()
            .map(|call| call.item.name.to_string())
            .collect();
        assert_eq!(callers, ["f"]);
    }

    /// REQ-9905, ADR-0439: find references on a Kotlin property finds the
    /// Java calls of its accessors, and definition on one leads back to it.
    #[test]
    fn a_kotlin_property_is_found_at_its_java_accessor_calls() {
        let kt = "package p\nclass Box { var size: Int = 0 }";
        let java = "package q;\nimport p.Box;\nclass User { int f(Box b) { b.setSize(2); return b.getSize(); } }";
        let mut db = TestDb::new();
        let (kt_file, _) = db.add_kotlin(kt);
        let (java_file, java_id) = db.add_java(java);
        db.seal_workspace();
        let found: Vec<_> = refs(&db, kt_file, kt, "size", 0, false)
            .into_iter()
            .filter(|(file, _, _)| *file == java_id)
            .map(|(_, start, _)| start)
            .collect();
        assert_eq!(found, [at(java, "setSize", 0), at(java, "getSize", 0)]);
        let back = vlie_service::definition(db.db(), java_file, at(java, "getSize", 0));
        assert!(
            matches!(&back[..], [vlie_service::Destination::Workspace(t)] if t.focus_range.start() == at(kt, "size", 0)),
            "{back:?}"
        );
    }

    /// REQ-9905, ADR-0439, #759: a Kotlin top-level function is a member of
    /// its file's facade, found at a Kotlin call and at a Java call through
    /// `BoxKt`, and a top-level property at its Java accessor call.
    #[test]
    fn a_kotlin_top_level_declaration_is_found_through_its_facade() {
        let kt =
            "package p\nfun top(): Int = 1\nvar version: String = \"1\"\nfun other(): Int = top()";
        let java = "package q;\nimport p.BoxKt;\nclass User { int f() { BoxKt.setVersion(\"2\"); return BoxKt.top(); } }";
        let mut db = TestDb::new();
        let use_kt = "package p\nfun again(): Int = top() + version.length";
        let (kt_file, kt_id) = db.add_file_at("/w/p/Box.kt", kt, vlie_salsa::Language::Kotlin);
        let (_, use_id) = db.add_file_at("/w/p/Use.kt", use_kt, vlie_salsa::Language::Kotlin);
        let (_, java_id) = db.add_java(java);
        db.seal_workspace();
        let top = refs(&db, kt_file, kt, "top", 0, false);
        let at_top: Vec<_> = top.iter().map(|&(file, start, _)| (file, start)).collect();
        assert!(at_top.contains(&(kt_id, at(kt, "top", 1))), "{top:?}");
        assert!(at_top.contains(&(use_id, at(use_kt, "top", 0))), "{top:?}");
        assert!(at_top.contains(&(java_id, at(java, "top", 0))), "{top:?}");
        let version = refs(&db, kt_file, kt, "version", 0, false);
        assert_eq!(
            version
                .iter()
                .map(|&(file, start, _)| (file, start))
                .collect::<Vec<_>>(),
            [
                (use_id, at(use_kt, "version", 0)),
                (java_id, at(java, "setVersion", 0))
            ]
        );
    }

    /// Where definition on the `nth` match of `needle` in `file` leads, as
    /// an offset in a workspace file.
    pub(super) fn definition_at(
        db: &TestDb,
        file: SourceFile,
        text: &str,
        needle: &str,
        nth: usize,
    ) -> Option<TextSize> {
        match &vlie_service::definition(db.db(), file, at(text, needle, nth))[..] {
            [vlie_service::Destination::Workspace(t)] => Some(t.focus_range.start()),
            _ => None,
        }
    }

    /// REQ-9905: a setter's parameter hides a member in the setter alone.
    #[test]
    fn definition_in_a_getter_skips_the_setter_parameter() {
        let text = "class C(val value: String) {\n  var x: String = \"\"\n    \
                    get() { return value.trim() }\n    set(value) { field = value } }";
        let mut db = TestDb::new();
        let (file, _) = db.add_kotlin(text);
        db.seal_workspace();
        assert_eq!(
            definition_at(&db, file, text, "value.trim", 0),
            Some(at(text, "value: String", 0))
        );
        assert_eq!(
            definition_at(&db, file, text, "value }", 0),
            Some(at(text, "value) {", 0))
        );
    }

    /// ADR-0679: go to definition on a Java call of a Kotlin property's
    /// setter, which kotlinc appends after the class's members, lands on
    /// the property, and hover there shows its Java-style declaration.
    #[test]
    fn definition_on_a_java_setter_call_lands_on_the_kotlin_property() {
        let kt = "package p\nclass Box {\n  fun clear() {}\n  var size: Int = 0\n}";
        let java =
            "package q;\nimport p.Box;\nclass User { void f(Box b) { b.setSize(2); b.clear(); } }";
        let mut db = TestDb::new();
        db.add_kotlin(kt);
        let (java_file, _) = db.add_java(java);
        db.seal_workspace();
        assert_eq!(
            definition_at(&db, java_file, java, "setSize", 0),
            Some(at(kt, "size", 0))
        );
        assert_eq!(
            definition_at(&db, java_file, java, "clear", 0),
            Some(at(kt, "clear", 0))
        );
        let hover = vlie_service::hover(db.db(), java_file, at(java, "setSize", 0)).unwrap();
        assert!(
            hover.markdown.contains("void setSize(int"),
            "{}",
            hover.markdown
        );
    }

    /// ADR-0679: what a companion object and an object put on the JVM, a
    /// static field, a static copy of a `@JvmStatic` function and the
    /// `INSTANCE` field, leads from Java to the Kotlin declaration, and find
    /// references on the Kotlin declaration counts the Java use.
    #[test]
    fn kotlin_static_members_lead_from_java_to_their_declarations() {
        let kt = "package p\nclass Outer {\n  companion object {\n    @JvmField val NAME = \"n\"\n    \
                  @JvmStatic fun make(): Int = 1\n  }\n}\nobject Reg { fun ping(): Int = 1 }";
        let java = "package q;\nimport p.Outer;\nimport p.Reg;\n\
                    class User { Object f() { Reg.INSTANCE.ping(); Outer.make(); return Outer.NAME; } }";
        let mut db = TestDb::new();
        let (kt_file, _) = db.add_kotlin(kt);
        let (java_file, java_id) = db.add_java(java);
        db.seal_workspace();
        assert_eq!(
            definition_at(&db, java_file, java, "NAME", 0),
            Some(at(kt, "NAME", 0))
        );
        assert_eq!(
            definition_at(&db, java_file, java, "make", 0),
            Some(at(kt, "make", 0))
        );
        assert_eq!(
            definition_at(&db, java_file, java, "INSTANCE", 0),
            Some(at(kt, "Reg", 0))
        );
        let make = refs(&db, kt_file, kt, "make", 0, false);
        assert!(
            make.contains(&(java_id, at(java, "make", 0), ReferenceKind::Read)),
            "{make:?}"
        );
        let name = refs(&db, kt_file, kt, "NAME", 0, false);
        assert!(
            name.contains(&(java_id, at(java, "NAME", 0), ReferenceKind::Read)),
            "{name:?}"
        );
    }

    /// ADR-0679: a Kotlin top-level function `@JvmName` renames for Java is
    /// one symbol under both names: definition on the Java call lands on it,
    /// and find references counts the Java call and the Kotlin one.
    #[test]
    fn a_renamed_top_level_function_is_one_symbol_in_both_languages() {
        let kt = "package p\n@JvmName(\"topIt\")\nfun top(): Int = 1\nfun other(): Int = top()";
        let java = "package q;\nclass User { int f() { return p.BoxKt.topIt(); } }";
        let mut db = TestDb::new();
        let (kt_file, kt_id) = db.add_file_at("/w/p/Box.kt", kt, vlie_salsa::Language::Kotlin);
        let (java_file, java_id) = db.add_java(java);
        db.seal_workspace();
        // `top(): Int` is the declaration, past the `@JvmName` that spells
        // `topIt`.
        assert_eq!(
            definition_at(&db, java_file, java, "topIt", 0),
            Some(at(kt, "top(): Int", 0))
        );
        let found: Vec<_> = refs(&db, kt_file, kt, "top(): Int", 0, false)
            .into_iter()
            .map(|(file, start, _)| (file, start))
            .collect();
        assert!(
            found.contains(&(java_id, at(java, "topIt", 0))),
            "{found:?}"
        );
        assert!(found.contains(&(kt_id, at(kt, "top()", 1))), "{found:?}");
    }

    /// ADR-0679: Java sees the parts of a `@JvmMultifileClass` facade as one
    /// class, so a call of a function another part declares resolves, and
    /// definition on it lands in that part's file.
    #[test]
    fn a_java_call_reaches_every_part_of_a_multifile_facade() {
        let head = "@file:JvmName(\"Util\")\n@file:JvmMultifileClass\npackage p\n";
        let a = format!("{head}fun first(): Int = 1");
        let b = format!("{head}fun second(): Int = 2");
        let java =
            "package q;\nclass User { int f() { return p.Util.first() + p.Util.second(); } }";
        let mut db = TestDb::new();
        let (_, a_id) = db.add_file_at("/w/p/A.kt", &a, vlie_salsa::Language::Kotlin);
        let (_, b_id) = db.add_file_at("/w/p/B.kt", &b, vlie_salsa::Language::Kotlin);
        let (java_file, _) = db.add_java(java);
        db.seal_workspace();
        for (name, file, text) in [("first", a_id, &a), ("second", b_id, &b)] {
            let found = vlie_service::definition(db.db(), java_file, at(java, name, 0));
            assert!(
                matches!(&found[..], [vlie_service::Destination::Workspace(t)]
                    if t.file == file && t.focus_range.start() == at(text, name, 0)),
                "{name}: {found:?}"
            );
        }
    }

    /// REQ-9905: a Kotlin property is searched under the accessor names Java
    /// calls it by.
    #[test]
    fn a_kotlin_property_is_searched_by_its_jvm_names() {
        let text = "package p\nclass Box { var size: Int = 0 }";
        let (db, file) = TestDb::single_kotlin(text);
        let symbol = symbol_at(db.db(), file, at(text, "size", 0)).unwrap();
        let names = Spellings::of(db.db(), &symbol).unwrap().names();
        assert_eq!(names, ["size", "getSize", "setSize"].map(SmolStr::new));
    }

    /// REQ-8604, REQ-1337: a call through a sibling override, one that
    /// overrides the same method, can run the method, so it is found from
    /// an override that isn't the root.
    #[test]
    fn a_method_is_found_through_its_sibling_overrides() {
        let text = "class Base { void run() {} }\nclass A extends Base { void run() {} }\n\
                    class B extends Base { void run() {} }\n\
                    class User { void f(B b) { b.run(); } }";
        let mut db = TestDb::new();
        let (file, id) = db.add_java(text);
        db.seal_workspace();
        assert_eq!(
            refs(&db, file, text, "run", 1, false),
            [(id, at(text, "run", 3), ReferenceKind::Read)]
        );
    }

    #[test]
    fn property_override_references_include_interface_and_child() {
        let kt = "interface Named { val name: String }\nclass User(override val name: String) : Named\nfun show(n: Named) = n.name\nfun showUser(u: User) = u.name";
        let mut db = TestDb::new();
        let (file, id) = db.add_kotlin(kt);
        db.seal_workspace();
        let expected = [2, 3].map(|n| (id, at(kt, "name", n), ReferenceKind::Read));
        for declaration in [0, 1] {
            assert_eq!(refs(&db, file, kt, "name", declaration, false), expected);
        }
    }

    #[test]
    fn property_override_references_include_siblings_and_java_accessors() {
        let java = "package p; public interface Named { String getName(); }";
        let kt = "package p\ninterface Other { val name: String }\nclass User(override val name: String) : Named, Other\nclass Peer(override val name: String) : Other\nfun a(n: Named) = n.name\nfun b(n: Other) = n.name\nfun c(n: User) = n.name\nfun d(n: Peer) = n.name";
        let mut db = TestDb::new();
        let (java_file, _) = db.add_java(java);
        let (file, id) = db.add_kotlin(kt);
        db.seal_workspace();
        let expected = [3, 4, 5, 6].map(|n| (id, at(kt, "name", n), ReferenceKind::Read));
        assert_eq!(refs(&db, file, kt, "name", 1, false), expected);
        assert_eq!(refs(&db, java_file, java, "getName", 0, false), expected);
    }

    #[test]
    fn property_override_references_include_anonymous_members() {
        let kt = "package p\ninterface Named { val name: String }\nfun make() = object : Named { override val name = \"x\"; fun read() = name }";
        let java = "package p; class J { Named make() { return new Named() { public String getName() { return \"x\"; } String read() { return getName(); } }; } }";
        let mut db = TestDb::new();
        let (file, id) = db.add_kotlin(kt);
        let (java_file, java_id) = db.add_java(java);
        db.seal_workspace();
        let expected = [
            (id, at(kt, "name", 2), ReferenceKind::Read),
            (java_id, at(java, "getName", 1), ReferenceKind::Read),
        ];
        assert_eq!(refs(&db, file, kt, "name", 0, false), expected);
        assert_eq!(refs(&db, file, kt, "name", 1, false), expected);
        assert_eq!(refs(&db, java_file, java, "getName", 0, false), expected);
    }

    /// REQ-9971: a Kotlin write through a Java setter is a write reference to
    /// the setter, and one that reads the property first is a reference to
    /// the getter too. A read isn't a reference to the setter.
    #[test]
    fn a_java_setter_is_found_in_its_kotlin_writes() {
        let java = "package p;\npublic class J { private int size; \
                    public int getSize() { return size; } \
                    public void setSize(int s) { size = s; } }";
        let kt = "package q\nimport p.J\nfun f(j: J): Int {\n j.size = 1\n j.size += 2\n \
                  j.size++\n return j.size\n}";
        let mut db = TestDb::new();
        let (java_file, _) = db.add_file_at("src/p/J.java", java, vlie_salsa::Language::Java);
        let (_, kt_id) = db.add_file_at("src/q/F.kt", kt, vlie_salsa::Language::Kotlin);
        db.seal_workspace();
        let starts = |method: &str| -> Vec<TextSize> {
            refs(&db, java_file, java, method, 0, false)
                .into_iter()
                .filter(|(file, ..)| *file == kt_id)
                .map(|(_, start, _)| start)
                .collect()
        };
        let uses: Vec<TextSize> = (0..4).map(|n| at(kt, "size", n)).collect();
        assert_eq!(starts("setSize"), uses[..3]);
        assert_eq!(starts("getSize"), uses[1..]);
        let write = refs(&db, java_file, java, "setSize", 0, false);
        assert!(
            write.contains(&(kt_id, uses[0], ReferenceKind::Write)),
            "{write:?}"
        );
    }

    /// REQ-9929: a member named after `?.` is found, and go to definition on
    /// it leads to the member.
    #[test]
    fn a_member_of_a_safe_call_is_found() {
        let kt = "class K { var size = 0\n fun grow() {} }\n\
                  fun f(k: K?) { k?.size\n k?.size = 1\n k?.grow() }";
        let mut db = TestDb::new();
        let (file, id) = db.add_kotlin(kt);
        db.seal_workspace();
        assert_eq!(
            refs(&db, file, kt, "size", 0, false),
            [
                (id, at(kt, "size", 1), ReferenceKind::Read),
                (id, at(kt, "size", 2), ReferenceKind::Write),
            ]
        );
        assert_eq!(
            refs(&db, file, kt, "grow", 0, false),
            [(id, at(kt, "grow", 1), ReferenceKind::Read)]
        );
        for (name, nth) in [("size", 1), ("size", 2), ("grow", 1)] {
            assert_eq!(
                definition_at(&db, file, kt, name, nth),
                Some(at(kt, name, 0)),
                "{name} {nth}"
            );
        }
    }

    /// Two compilation views of one source file report a reference once.
    #[test]
    fn a_reference_two_views_report_is_found_once() {
        let lib = "package p;\npublic class Lib { public static void go() {} }";
        let user = "package q;\nclass User { void f() { p.Lib.go(); } }";
        let mut db = TestDb::new();
        let (lib_file, _) = db.add_file_at("/w/src/p/Lib.java", lib, vlie_salsa::Language::Java);
        let (_, main) = db.add_file_at("/w/src/q/User.java", user, vlie_salsa::Language::Java);
        let (_, secondary) = db.add_file_at("/w/src/q/User.java", user, vlie_salsa::Language::Java);
        db.seal_workspace();
        let found = refs(&db, lib_file, lib, "go", 0, false);
        assert_eq!(found, [(main, at(user, "go", 0), ReferenceKind::Read)]);
        let symbol = symbol_at(db.db(), lib_file, at(lib, "go", 0)).unwrap();
        let per_view: Vec<_> = find_references_in_views(db.db(), &symbol)
            .into_iter()
            .map(|hit| (hit.file, hit.range.start(), hit.kind))
            .collect();
        assert_eq!(
            per_view,
            [
                (main, at(user, "go", 0), ReferenceKind::Read),
                (secondary, at(user, "go", 0), ReferenceKind::Read),
            ]
        );
    }

    /// REQ-1335: a public member of a private nested class is searched in
    /// the nested class's file only, because no other file can name it.
    #[test]
    fn a_member_of_a_private_nested_class_is_searched_in_its_file() {
        let a = "class A { private static class Inner { public void go() {} } }";
        let b = "class B { void go() {} }";
        let mut db = TestDb::new();
        let (a_file, a_id) = db.add_java(a);
        db.add_java(b);
        db.seal_workspace();
        let symbol = symbol_at(db.db(), a_file, at(a, "go", 0)).unwrap();
        assert_eq!(candidate_files(db.db(), &symbol), [a_id]);
    }

    /// A Kotlin `internal` declaration is searched in its own module's
    /// files only.
    #[test]
    fn an_internal_declaration_is_searched_in_its_module() {
        use std::collections::BTreeMap;

        let a = "package p\ninternal fun helper() {}";
        let b = "package p\nfun user() { helper() }";
        let c = "package p\nfun other() {}";
        let mut db = TestDb::new();
        let (a_file, a_id) = db.add_kotlin(a);
        let (_, b_id) = db.add_kotlin(b);
        let (_, c_id) = db.add_kotlin(c);
        let (_, loose) = db.add_kotlin("package p\nfun loose() { helper() }");
        db.seal_workspace();
        let by_file = BTreeMap::from([
            (a_id, SmolStr::new("core")),
            (b_id, SmolStr::new("core")),
            (c_id, SmolStr::new("app")),
        ]);
        let modules = vlie_salsa::ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
        db.db_mut().set_module_assignments(modules);
        let symbol = symbol_at(db.db(), a_file, at(a, "helper", 0)).unwrap();
        assert_eq!(candidate_files(db.db(), &symbol), [a_id, b_id, loose]);
    }

    #[test]
    fn private_and_internal_type_aliases_narrow_candidate_files() {
        use std::collections::BTreeMap;

        let a = "package p\nprivate typealias Hidden = Int\ninternal typealias Scoped = Int\n";
        let mut db = TestDb::new();
        let (a_file, a_id) = db.add_kotlin(a);
        let (_, b_id) = db.add_kotlin("package p\nval x = 1\n");
        let (_, c_id) = db.add_kotlin("package p\nval y = 2\n");
        let (_, loose) = db.add_kotlin("package p\nval z = 3\n");
        db.seal_workspace();
        let by_file = BTreeMap::from([
            (a_id, SmolStr::new("core")),
            (b_id, SmolStr::new("core")),
            (c_id, SmolStr::new("app")),
        ]);
        let modules = vlie_salsa::ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
        db.db_mut().set_module_assignments(modules);
        let private_alias = symbol_at(db.db(), a_file, at(a, "Hidden", 0)).unwrap();
        assert_eq!(candidate_files(db.db(), &private_alias), [a_id]);
        let internal_alias = symbol_at(db.db(), a_file, at(a, "Scoped", 0)).unwrap();
        assert_eq!(
            candidate_files(db.db(), &internal_alias),
            [a_id, b_id, loose]
        );
    }

    #[test]
    fn nested_and_friend_type_alias_visibility_narrows_candidates() {
        use std::collections::BTreeMap;

        let a = "package p\n\
                 private class PrivHost { typealias InnerPriv = Int }\n\
                 internal class IntHost { typealias InnerInt = Int }\n";
        let mut db = TestDb::new();
        let (a_file, a_id) = db.add_kotlin(a);
        let (_, friend_id) = db.add_kotlin("package p\nval f = 1\n");
        let (_, other_id) = db.add_kotlin("package p\nval o = 2\n");
        db.seal_workspace();
        let core = vlie_salsa::CompilationId {
            module: SmolStr::new("core"),
            name: SmolStr::new("main"),
        };
        let core_test = vlie_salsa::CompilationId {
            module: SmolStr::new("core"),
            name: SmolStr::new("test"),
        };
        let app = vlie_salsa::CompilationId {
            module: SmolStr::new("app"),
            name: SmolStr::new("main"),
        };
        let by_file = BTreeMap::from([
            (a_id, core.clone()),
            (friend_id, core_test.clone()),
            (other_id, app.clone()),
        ]);
        let compilations = BTreeMap::from([
            (core.clone(), vlie_salsa::Compilation::default()),
            (
                core_test,
                vlie_salsa::Compilation {
                    friend_compilations: vec![core],
                    ..Default::default()
                },
            ),
            (app, vlie_salsa::Compilation::default()),
        ]);
        let table = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
        db.db_mut().set_file_compilations(table);
        let by_module = BTreeMap::from([
            (a_id, SmolStr::new("core")),
            (friend_id, SmolStr::new("core-test")),
            (other_id, SmolStr::new("app")),
        ]);
        let modules = vlie_salsa::ModuleAssignments::new(db.db(), by_module, BTreeMap::new());
        db.db_mut().set_module_assignments(modules);

        let inner_priv = symbol_at(db.db(), a_file, at(a, "InnerPriv", 0)).unwrap();
        assert_eq!(candidate_files(db.db(), &inner_priv), [a_id]);
        let inner_int = symbol_at(db.db(), a_file, at(a, "InnerInt", 0)).unwrap();
        assert_eq!(candidate_files(db.db(), &inner_int), [a_id, friend_id]);
    }

    #[test]
    fn find_references_orders_same_start_ties_deterministically() {
        let kt = "class Counter { var n: Int = 0 }\nfun bump(c: Counter) { c.n += 1 }\n";
        let mut db = TestDb::new();
        let (file, _) = db.add_kotlin(kt);
        db.seal_workspace();
        let sym = symbol_at(db.db(), file, at(kt, "n: Int", 0)).unwrap();
        let found = find_references(db.db(), &sym, true);
        let at_bump: Vec<_> = found
            .iter()
            .filter(|r| r.range.start() == at(kt, "n += 1", 0))
            .collect();
        assert!(!at_bump.is_empty());
        assert!(
            found.windows(2).all(|pair| {
                let key = |r: &Reference| (r.file, r.range.start(), r.range.end(), r.kind as u8);
                key(&pair[0]) <= key(&pair[1])
            }),
            "references not sorted by (file, start, end, kind): {found:?}"
        );
    }

    /// Regression: in a synced compilation whose Java and Kotlin sources share
    /// one platform (`kotlin_platform: None`), Go to Implementation and Find
    /// References starting from a Java call to `Runnable.run` still reach a
    /// Kotlin class overriding `run()`.
    #[test]
    fn java_to_kotlin_override_references_and_implementations_in_shared_platform_compilation() {
        use std::collections::BTreeMap;

        let Some(jdk) = vlie_stubs::jdk_jar_entry() else {
            vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let java = "package p;\nclass Caller { void invoke(Runnable r) { r.run(); } }\n";
        let kt = "package p\nclass Job : Runnable {\n    override fun run() {}\n}\nfun trigger(j: Job) { j.run() }\n";
        let mut db = TestDb::new();
        let (java_file, java_id) = db.add_java(java);
        let (_, kt_id) = db.add_kotlin(kt);
        db.seal_workspace();
        let classpath =
            vlie_salsa::ClasspathInput::new(db.db(), std::sync::Arc::from([jdk.clone()]));
        db.db_mut().set_classpath(classpath);

        let main = vlie_salsa::CompilationId {
            module: SmolStr::new(":app"),
            name: SmolStr::new("main"),
        };
        let by_file = BTreeMap::from([(java_id, main.clone()), (kt_id, main.clone())]);
        let compilations = BTreeMap::from([(main, vlie_salsa::Compilation::default())]);
        let table = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
        db.db_mut().set_file_compilations(table);

        let impls = vlie_service::implementation::implementation(db.db(), java_file, at(java, "run", 0));
        assert!(
            impls.iter().any(|t| t.file == kt_id),
            "Go to Implementation on Java Runnable.run must include Kotlin Job.run: {impls:?}"
        );

        let found = refs(&db, java_file, java, "run", 0, true);
        assert!(
            found
                .iter()
                .any(|&(file, offset, _)| file == kt_id && offset == at(kt, "run", 1)),
            "Find References on Java Runnable.run must include Kotlin Job.run() call: {found:?}"
        );
    }

