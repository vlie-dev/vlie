// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reference search regression tests.

#[cfg(test)]
pub mod tests {
    use rowan::TextSize;
    use vlie_salsa::TestDb;

    use crate::references_tests::{at, refs};
    use rowan::TextRange;
    use vlie_analysis::references::ReferenceKind;
    use vlie_hir_queries::DefKind;
    use vlie_ide_symbol_queries::references::find_references;
    use vlie_ide_symbol_queries::symbol_at;

    /// REQ-1334: an annotation refers to its type in both languages, so a
    /// rename reaches each use, and a Java one to each element it names.
    #[test]
    fn annotations_refer_to_their_types_and_elements() {
        let java = "package p;\n@interface Ann { int n() default 0; }\n\
                    @Ann class A { @p.Ann(n = 2) void f() {} }\n";
        let kotlin = "package p\n@Ann class K { @get:Ann val a = 1 }\n@[Ann] fun g() {}\n";
        let mut db = TestDb::new();
        let file = db
            .add_file_at("p/A.java", java, vlie_salsa::Language::Java)
            .0;
        let other = db
            .add_file_at("p/k.kt", kotlin, vlie_salsa::Language::Kotlin)
            .1;
        db.seal_workspace();
        let id = file.file_id(db.db());
        let uses = |needle: &str| -> Vec<(vlie_core::FileId, TextSize)> {
            refs(&db, file, java, needle, 0, false)
                .into_iter()
                .map(|(file, start, _)| (file, start))
                .collect()
        };
        assert_eq!(
            uses("Ann {"),
            [
                (id, at(java, "Ann class", 0)),
                (id, at(java, "Ann(n", 0)),
                (other, at(kotlin, "Ann class", 0)),
                (other, at(kotlin, "Ann val", 0)),
                (other, at(kotlin, "Ann]", 0)),
            ]
        );
        assert_eq!(uses("n()"), [(id, at(java, "n = 2", 0))]);
    }

    /// REQ-1334, ADR-0766: a class literal, a qualified constant and enum
    /// constants in annotation element values are references.
    #[test]
    fn names_in_element_values_are_references() {
        let text = vlie_ide_symbol_queries::navigation::tests::ELEMENT_VALUES;
        let mut db = TestDb::new();
        let file = db
            .add_file_at("q/U.java", text, vlie_salsa::Language::Java)
            .0;
        db.seal_workspace();
        let starts = |needle: &str| -> Vec<TextSize> {
            refs(&db, file, text, needle, 0, false)
                .into_iter()
                .map(|(_, start, _)| start)
                .collect()
        };
        assert_eq!(starts("C {}"), [at(text, "C.class", 0)]);
        assert_eq!(starts("K = 1"), [at(text, "K)", 0), at(text, "K)", 1)]);
        assert_eq!(
            starts("Inner {"),
            [at(text, "Inner.K", 0), at(text, "Inner.K", 1)]
        );
        assert_eq!(
            starts("Outer {"),
            [at(text, "Outer.Inner", 0), at(text, "Outer.Inner", 1)]
        );
        assert_eq!(starts("V, W"), [at(text, "V; }", 0)]);
        assert_eq!(starts("W }"), [at(text, "W)", 0)]);
    }

    #[test]
    fn a_local_is_found_with_its_writes() {
        let text =
            "class A { int f() { int count = 1; count = count + 1; count++; return count; } }";
        let mut db = TestDb::new();
        let (file, id) = db.add_java(text);
        db.seal_workspace();
        let c = |nth| at(text, "count", nth);
        // From any occurrence, the same set comes back.
        for nth in 0..5 {
            assert_eq!(
                refs(&db, file, text, "count", nth, true),
                [
                    (id, c(0), ReferenceKind::Declaration),
                    (id, c(1), ReferenceKind::Write),
                    (id, c(2), ReferenceKind::Read),
                    (id, c(3), ReferenceKind::Write),
                    (id, c(4), ReferenceKind::Read),
                ],
                "from occurrence {nth}"
            );
        }
        let without = refs(&db, file, text, "count", 0, false);
        assert_eq!(without.len(), 4);
    }

    /// A call of a local value has no expression for its callee.
    #[test]
    fn a_local_value_is_found_at_its_calls() {
        let text = "fun f() { var run = {}\n  run()\n  val o = object { fun g() = run() }\n}";
        let mut db = TestDb::new();
        let (file, id) = db.add_kotlin(text);
        db.seal_workspace();
        let run = |nth| at(text, "run", nth);
        assert_eq!(
            refs(&db, file, text, "run", 1, true),
            [
                (id, run(0), ReferenceKind::Declaration),
                (id, run(1), ReferenceKind::Read),
                (id, run(2), ReferenceKind::Read),
            ]
        );
    }

    /// REQ-9905, REQ-9930: an infix call spells its function between its
    /// operands, and a call of a value spells the value, whose name is also
    /// where it calls the value's `invoke`.
    #[test]
    fn an_infix_call_names_its_function_and_a_value_call_its_value() {
        let text = "class Money { infix fun of(o: Money): Money = o\n\
                    operator fun invoke(): Money = this }\n\
                    class H(val of: Money, val v: Money, val invoke: H)\n\
                    fun f(a: Money, h: H) { a of h.of\n h.invoke.v() }";
        let mut db = TestDb::new();
        let (file, id) = db.add_kotlin(text);
        db.seal_workspace();
        assert_eq!(
            refs(&db, file, text, "of(", 0, false),
            [(id, at(text, "of h", 0), ReferenceKind::Read)]
        );
        assert_eq!(
            refs(&db, file, text, "invoke()", 0, false),
            [(id, at(text, "v() }", 0), ReferenceKind::Operator)]
        );
    }

    /// A short template contributes a read at its name, excluding the dollar.
    #[test]
    fn a_kotlin_short_template_names_the_property() {
        let mut db = TestDb::new();
        let declaration = "package p\nval size = 1";
        let reader = r#"package p
val read = "$size"
val literal = "\$size"
"#;
        let (file, _) = db.add_kotlin(declaration);
        let (_, reader_id) = db.add_kotlin(reader);
        db.seal_workspace();
        let symbol = symbol_at(db.db(), file, at(declaration, "size", 0)).unwrap();
        let references = find_references(db.db(), &symbol, false);
        assert_eq!(references.len(), 1);
        assert_eq!(references[0].file, reader_id);
        assert_eq!(references[0].kind, ReferenceKind::Read);
        assert_eq!(
            references[0].range,
            TextRange::at(at(reader, "size", 0), TextSize::of("size"))
        );
    }

    #[test]
    fn package_segments_agree_across_declarations_imports_and_qualified_types() {
        let lib = "package demo.api; public class Box {}";
        let user = "package other\nimport demo.api.Box\nclass User(val item: demo.api.Box)";
        let mut db = TestDb::new();
        let (file, id) = db.add_java(lib);
        let (source, other) = db.add_kotlin(user);
        db.seal_workspace();
        assert!(matches!(
            symbol_at(db.db(), source, at(user, "Box", 0)),
            Some(DefKind::Type(_))
        ));
        for name in ["demo", "api"] {
            let references = refs(&db, file, lib, name, 0, false);
            assert_eq!(
                references,
                [
                    (other, at(user, name, 0), ReferenceKind::Import),
                    (other, at(user, name, 1), ReferenceKind::TypeRef),
                ]
            );
            let all = refs(&db, file, lib, name, 0, true);
            assert_eq!(all.len(), 3);
            assert!(all.contains(&(id, at(lib, name, 0), ReferenceKind::Declaration)));
        }
    }
}
