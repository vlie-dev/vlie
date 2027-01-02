// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_core::Language;
use vlie_extension_abi as api;
use vlie_ide_declaration_rendering::api_types::{type_at_offset, type_text};
use vlie_salsa::{AvailabilityLevel, TestDb};

fn class(name: &str, nullable: api::Nullness) -> api::Type {
    api::Type::Class {
        name: name.into(),
        args: Vec::new(),
        nullable,
    }
}

#[test]
fn owned_types_keep_java_and_kotlin_spelling() {
    let nullable = class("Box", api::Nullness::Nullable);
    let wildcard = |bound| api::Type::Wildcard {
        bound: Some((bound, Box::new(nullable.clone()))),
    };
    let cases = [
        (nullable.clone(), "Box", "Box?"),
        (class("Box", api::Nullness::Unknown), "Box", "Box"),
        (api::Type::Primitive("int".into()), "int", "int"),
        (api::Type::Other, "<unknown>", "<unknown>"),
        (api::Type::Wildcard { bound: None }, "?", "*"),
        (
            wildcard(api::WildcardBound::Extends),
            "? extends Box",
            "out Box?",
        ),
        (
            wildcard(api::WildcardBound::Super),
            "? super Box",
            "in Box?",
        ),
        (
            api::Type::Array {
                element: Box::new(nullable.clone()),
                nullable: api::Nullness::Nullable,
            },
            "Box[]",
            "kotlin.Array<Box?>?",
        ),
        (
            api::Type::Intersection(vec![nullable.clone(), class("A", api::Nullness::NotNull)]),
            "Box & A",
            "Box? & A",
        ),
        (
            api::Type::Class {
                name: "Pair".into(),
                args: vec![nullable.clone(), api::Type::Wildcard { bound: None }],
                nullable: api::Nullness::NotNull,
            },
            "Pair<Box, ?>",
            "Pair<Box?, *>",
        ),
        (
            api::Type::Function {
                receiver: Some(Box::new(class("Receiver", api::Nullness::NotNull))),
                params: vec![nullable.clone(), class("A", api::Nullness::NotNull)],
                ret: Box::new(nullable),
                suspend: true,
                kind: api::FunctionKind::Function,
                nullable: api::Nullness::Nullable,
            },
            "suspend Receiver.(Box, A) -> Box",
            "(suspend Receiver.(Box?, A) -> Box?)?",
        ),
    ];
    for (ty, java, kotlin) in cases {
        assert_eq!(type_text(&ty, false), java, "{ty:?}");
        assert_eq!(type_text(&ty, true), kotlin, "{ty:?}");
    }
}

#[test]
fn declared_type_is_unavailable_until_semantic_analysis() {
    for (language, text, expected) in [
        (Language::Java, "class C { int answer; }", "int"),
        (Language::Kotlin, "class C { val answer: Int = 1 }", "Int"),
    ] {
        let mut db = TestDb::at_availability(AvailabilityLevel::Lexical);
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let offset = TextSize::try_from(text.find("answer").unwrap() + 1).unwrap();
        for level in [
            AvailabilityLevel::Lexical,
            AvailabilityLevel::OpenFilesParsed,
            AvailabilityLevel::FullyParsed,
        ] {
            db.set_availability(level);
            assert!(type_at_offset(db.db(), file, offset).is_none());
        }
        db.set_availability(AvailabilityLevel::FullSemantic);
        let ty = type_at_offset(db.db(), file, offset).unwrap();
        assert_eq!(type_text(&ty, language.is_kotlin()), expected);
        assert!(type_at_offset(db.db(), file, TextSize::from(1_000)).is_none());
    }
}

#[test]
fn declaration_types_follow_their_named_source_declarations() {
    use vlie_ide_declaration_rendering::api_types::declaration_type;
    use vlie_ide_symbol_queries::symbol_at;

    let mut db = TestDb::new();
    let java = "package p; class Box<T> { Box() {} int count; T read() { return null; } }";
    let kotlin = "package p\nclass Holder<T> { val count: Int = 0\nfun read(): T = TODO() }\ntypealias Choice = Holder<String>";
    let (java_file, _) = db.add_java(java);
    let (kotlin_file, _) = db.add_kotlin(kotlin);
    db.seal_workspace();
    for (file, text, needle, expected, kotlin) in [
        (java_file, java, "Box<T>", "p.Box<T>", false),
        (java_file, java, "Box()", "p.Box<T>", false),
        (java_file, java, "count", "int", false),
        (java_file, java, "read()", "T", false),
        (kotlin_file, kotlin, "Holder<T>", "p.Holder<T>", true),
        (kotlin_file, kotlin, "count", "Int", true),
        (kotlin_file, kotlin, "read()", "T", true),
        (kotlin_file, kotlin, "Choice", "Holder<String>", true),
    ] {
        let at = TextSize::try_from(text.find(needle).unwrap() + 1).unwrap();
        let symbol = symbol_at(db.db(), file, at).unwrap();
        let ty = declaration_type(db.db(), &symbol).unwrap();
        assert_eq!(type_text(&ty, kotlin), expected, "{needle} in {text}");
    }
}

#[test]
fn inferred_types_distinguish_primitive_arrays_from_reference_arrays() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Arrays { public int[] numbers; public Box[] boxes; public static class Box {} }");
    let text = "package p\nfun f(a: Arrays) { val number = a.numbers; val objectArray = a.boxes }";
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();
    for (name, expected) in [
        ("number =", "kotlin.IntArray"),
        ("objectArray =", "kotlin.Array<p.Arrays.Box>"),
    ] {
        let at = TextSize::try_from(text.find(name).unwrap() + 1).unwrap();
        let ty = type_at_offset(db.db(), file, at).unwrap();
        assert_eq!(type_text(&ty, true), expected);
    }
}

#[test]
fn kotlin_member_and_top_level_inferred_types_keep_their_qualified_name() {
    use vlie_ide_declaration_rendering::api_types::declaration_type;
    use vlie_ide_symbol_queries::symbol_at;

    let mut db = TestDb::new();
    let source = "package p\nclass Value\nfun top() = Value()\nval initial = Value()\nval getter get() = Value()\nclass Holder { fun method() = Value(); val member = Value(); val access get() = Value() }";
    let (file, _) = db.add_kotlin(source);
    db.seal_workspace();
    for name in ["top()", "initial", "getter", "method()", "member", "access"] {
        let at = TextSize::try_from(source.find(name).unwrap() + 1).unwrap();
        let symbol = symbol_at(db.db(), file, at).unwrap();
        let ty = declaration_type(db.db(), &symbol).unwrap();
        assert_eq!(type_text(&ty, true), "p.Value", "{name}");
    }
}

#[test]
fn inferred_projection_and_function_types_preserve_arguments() {
    let mut db = TestDb::new();
    let source = "package p\nclass Box<T>\nclass Receiver\nfun f(producer: Box<out String>, consumer: Box<in Int>, unknown: Box<*>, cb: suspend Receiver.(Int) -> String, optional: Box<String>?) {\n val produced = producer\n val consumed = consumer\n val star = unknown\n val function = cb\n val nullable = optional\n}";
    let (file, _) = db.add_kotlin(source);
    db.seal_workspace();
    for (name, expected) in [
        ("produced =", "p.Box<out kotlin.String>"),
        ("consumed =", "p.Box<in kotlin.Int>"),
        ("star =", "p.Box<*>"),
        (
            "function =",
            "suspend p.Receiver.(kotlin.Int) -> kotlin.String",
        ),
        ("nullable =", "p.Box<kotlin.String>?"),
    ] {
        let at = TextSize::try_from(source.find(name).unwrap() + 1).unwrap();
        let ty = type_at_offset(db.db(), file, at).unwrap();
        assert_eq!(type_text(&ty, true), expected, "{name}");
    }
}

#[test]
fn enum_entries_and_unnamed_companions_have_their_declared_type() {
    let mut db = TestDb::new();
    let java = "package p; enum Season { SUMMER, WINTER }";
    let kotlin =
        "package p\nclass Holder { companion object {} }\nenum class Day { MONDAY, TUESDAY }";
    let java_file = db.add_java(java).0;
    let kotlin_file = db.add_kotlin(kotlin).0;
    db.seal_workspace();
    for (file, source, needle, expected, kotlin) in [
        (java_file, java, "SUMMER", "p.Season", false),
        (kotlin_file, kotlin, "MONDAY", "p.Day", true),
        (kotlin_file, kotlin, "companion", "p.Holder.Companion", true),
        (kotlin_file, kotlin, "object", "p.Holder.Companion", true),
    ] {
        let at = TextSize::try_from(source.find(needle).unwrap() + 1).unwrap();
        let ty = type_at_offset(db.db(), file, at).unwrap();
        assert_eq!(type_text(&ty, kotlin), expected, "{needle} in {source}");
    }
}

#[test]
fn type_parameter_and_package_symbols_have_no_declaration_value_type() {
    use vlie_ide_declaration_rendering::api_types::declaration_type;
    use vlie_ide_symbol_queries::{DefKind, symbol_at};

    let mut db = TestDb::new();
    let java = "package p; class Box<TypeParam> {}";
    let kotlin = "package p\nclass Holder<TypeParam>";
    let java_file = db.add_java(java).0;
    let kotlin_file = db.add_kotlin(kotlin).0;
    db.seal_workspace();
    for (file, source) in [(java_file, java), (kotlin_file, kotlin)] {
        let at = TextSize::try_from(source.find("TypeParam").unwrap() + 1).unwrap();
        let symbol = symbol_at(db.db(), file, at).unwrap();
        assert!(matches!(symbol, DefKind::TypeParam { .. }));
        assert!(declaration_type(db.db(), &symbol).is_none());
    }
    let package = DefKind::Package(vlie_salsa::Name::new(db.db(), smol_str::SmolStr::new("p")));
    assert!(declaration_type(db.db(), &package).is_none());
}

#[test]
fn inferred_unit_never_and_type_parameters_keep_language_types() {
    let source = "package p\nclass Box<T> { fun action() {}\nfun gather(value: T) { val copy = value; val unit = action(); val never: Nothing = return } }";
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    for (name, expected) in [
        ("copy =", "T"),
        ("unit =", "kotlin.Unit"),
        ("never:", "kotlin.Nothing"),
    ] {
        let at = TextSize::try_from(source.find(name).unwrap() + 1).unwrap();
        let ty = type_at_offset(db.db(), file, at).unwrap();
        assert_eq!(type_text(&ty, true), expected, "{name}");
    }
    let java = "class VoidDemo { void action() {} void use() { action(); } }";
    let (mut db, file) = TestDb::single_java(java);
    db.seal_workspace();
    for at in [
        java.find("action()").unwrap(),
        java.rfind("action()").unwrap(),
    ] {
        let ty = type_at_offset(db.db(), file, TextSize::try_from(at + 1).unwrap()).unwrap();
        assert_eq!(ty, api::Type::Primitive("void".into()));
    }
}

#[test]
fn inferred_java_intersection_capture_and_nested_array_types_are_owned() {
    let source = "package p; interface A {} interface B {} class Value {} class Box<T> { T read(){return null;} } class Use { void f(Object object, Box<? extends Value> box, int[][] matrix) { var intersection = (A & B) object; var captured = box.read(); var copied = matrix; } }";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    for (name, expected) in [
        ("intersection =", "p.A & p.B"),
        ("captured =", "p.Value"),
        ("read();", "p.Value"),
        ("copied =", "int[][]"),
    ] {
        let at = TextSize::try_from(source.find(name).unwrap() + 1).unwrap();
        let ty = type_at_offset(db.db(), file, at).unwrap();
        assert_eq!(type_text(&ty, false), expected, "{name}");
    }
}

#[test]
fn flexible_java_reference_array_keeps_the_platform_nullness_in_owned_type() {
    let mut db = TestDb::new();
    db.add_java("package p; public class Arrays { public int[][] matrix; public Box[] boxes; public static class Box {} }");
    let source = "package p\nfun copy(a: Arrays) { val values = a.boxes; val numbers = a.matrix }";
    let file = db.add_kotlin(source).0;
    db.seal_workspace();
    for (name, expected) in [
        ("values =", "kotlin.Array<p.Arrays.Box>"),
        ("boxes", "kotlin.Array<p.Arrays.Box>"),
        ("numbers =", "kotlin.Array<kotlin.IntArray>"),
    ] {
        let at = TextSize::try_from(source.find(name).unwrap() + 1).unwrap();
        let ty = type_at_offset(db.db(), file, at).unwrap();
        assert_eq!(type_text(&ty, true), expected, "{name}");
        let nullable = match ty {
            api::Type::Class { nullable, .. } | api::Type::Array { nullable, .. } => nullable,
            other => panic!("expected a reference array: {other:?}"),
        };
        assert_eq!(nullable, api::Nullness::Unknown, "{name}");
    }
}

#[test]
fn a_function_type_used_as_an_owned_receiver_is_parenthesized() {
    let fun = |nullable| api::Type::Function {
        receiver: None,
        params: vec![class("A", api::Nullness::NotNull)],
        ret: Box::new(class("B", api::Nullness::Nullable)),
        suspend: false,
        kind: api::FunctionKind::Function,
        nullable,
    };
    for (receiver, expected) in [
        (fun(api::Nullness::NotNull), "((A) -> B?).() -> C"),
        (fun(api::Nullness::Nullable), "((A) -> B?)?.() -> C"),
    ] {
        let outer = api::Type::Function {
            receiver: Some(Box::new(receiver)),
            params: Vec::new(),
            ret: Box::new(class("C", api::Nullness::NotNull)),
            suspend: false,
            kind: api::FunctionKind::Function,
            nullable: api::Nullness::NotNull,
        };
        assert_eq!(type_text(&outer, true), expected);
        assert_eq!(type_text(&outer, false), "((A) -> B).() -> C");
    }
}

#[test]
fn body_class_declaration_types_preserve_written_and_inferred_results() {
    use vlie_ide_declaration_rendering::api_types::declaration_type;
    use vlie_ide_symbol_queries::symbol_at;

    let mut db = TestDb::new();
    let java = "package p; class Host { void run() { class Local { int count; long read(){ return 1; } } new Host() { boolean check(){ return false; } }; } }";
    let kotlin = "package p\nclass Value\nclass Holder { fun run() { class Local { val count: Int = 0; fun read(): Int = 1; fun inferred() = Value() }\nval inner = object { val member get() = Value(); fun check(): Boolean = false } } }";
    let (java_file, _) = db.add_java(java);
    let (kotlin_file, _) = db.add_kotlin(kotlin);
    db.seal_workspace();
    for (file, source, needle, expected, kotlin) in [
        (java_file, java, "count", "int", false),
        (java_file, java, "read()", "long", false),
        (java_file, java, "check()", "boolean", false),
        (kotlin_file, kotlin, "count", "Int", true),
        (kotlin_file, kotlin, "read()", "Int", true),
        (kotlin_file, kotlin, "inferred()", "p.Value", true),
        (kotlin_file, kotlin, "member", "p.Value", true),
        (kotlin_file, kotlin, "check()", "Boolean", true),
    ] {
        let at = TextSize::try_from(source.find(needle).unwrap() + 1).unwrap();
        let symbol = symbol_at(db.db(), file, at).unwrap();
        let ty = declaration_type(db.db(), &symbol)
            .unwrap_or_else(|| panic!("missing type of {needle}"));
        assert_eq!(type_text(&ty, kotlin), expected, "{needle} in {source}");
        assert_eq!(type_at_offset(db.db(), file, at), Some(ty));
    }
}
