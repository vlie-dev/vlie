// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::prelude::*;
    use vlie_salsa::TestDb;

    use vlie_service::access::*;
    use vlie_service::completion::completion;

    /// Kotlin names the supertype and the class `super` stands for, and a
    /// protected member of another package is accessible through each form.
    #[test]
    fn a_qualified_super_reaches_a_protected_member() {
        for receiver in ["super", "super<Base>", "super@D", "super<Base>@D"] {
            let mut db = TestDb::new();
            db.add_kotlin("package p\nopen class Base { protected open fun hidden() {} }\n");
            let before = format!(
                "package q\nimport p.Base\nclass D : Base() {{\n    fun f() {{\n        {receiver}."
            );
            let text = format!("{before}\n    }}\n}}\n");
            let file = db.add_file_lang(&text, Language::Kotlin).0;
            db.seal_workspace();
            let found = completion(db.db(), file, TextSize::of(before.as_str()));
            assert!(
                found.items.iter().any(|item| item.label == "hidden"),
                "{receiver}: {:?}",
                found.items.iter().map(|i| &i.label).collect::<Vec<_>>()
            );
        }
    }

    /// The end of a class body is outside the class, and a class without its
    /// closing brace holds what follows it.
    #[test]
    fn a_position_after_a_class_body_is_outside_the_class() {
        for (language, text, classes) in [
            (Language::Java, "class A { class B { }| }", 1),
            (Language::Java, "class A { class B { |} }", 2),
            (Language::Java, "class A { class B { void f() { }|", 2),
            (Language::Kotlin, "class A { class B { }| }", 1),
            (Language::Kotlin, "class A { class B| }", 2),
        ] {
            let at = TextSize::of(text.split('|').next().unwrap());
            let mut db = TestDb::new();
            let file = db.add_file_lang(&text.replace('|', ""), language).0;
            db.seal_workspace();
            let root = vlie_parser::queries::full_cst(db.db(), file).cst();
            let access = Access::at(db.db(), file, &root, at);
            assert_eq!(access.classes.len(), classes, "{text}");
        }
    }

    /// A private member of a class that a body declares is reachable in the
    /// top-level class around it in Java (JLS 6.6.1), and in Kotlin inside
    /// the class alone.
    #[test]
    fn a_private_member_of_a_body_class_is_visible_where_its_language_says() {
        let java = Language::Java;
        let kotlin = Language::Kotlin;
        for (language, text, visible) in [
            (
                java,
                "class A { void f() { class L { int x; } } void g() { | } }",
                true,
            ),
            (
                java,
                "class A { void f() { class L { int x; } } } class B { | }",
                false,
            ),
            (
                kotlin,
                "fun f() { class L { val x = 1; fun g() { | } } }",
                true,
            ),
            (kotlin, "fun f() { class L { val x = 1 }; | }", false),
            (kotlin, "fun f() { class L { val x = 1 }| }", false),
        ] {
            let at = TextSize::of(text.split('|').next().unwrap());
            let mut db = TestDb::new();
            let file = db.add_file_lang(&text.replace('|', ""), language).0;
            db.seal_workspace();
            let db = db.db();
            let func = vlie_hir::file_functions(db, file)[0];
            let body = &vlie_hir::function_body(db, func).body;
            let local = vlie_hir::local_class_type_id(db, body, func, 0).unwrap();
            let root = vlie_parser::queries::full_cst(db, file).cst();
            let access = Access::at(db, file, &root, at);
            assert_eq!(
                access.visible(local, Visibility::Private, None),
                visible,
                "{text}"
            );
        }
    }

