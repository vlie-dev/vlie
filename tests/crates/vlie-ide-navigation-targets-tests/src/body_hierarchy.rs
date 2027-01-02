// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_ide_navigation_targets::{
    Destination,
    hierarchy_calls::{incoming_calls, outgoing_calls},
    navigation_ext::{body_callable_at, callable_item, definition},
};
use vlie_ide_symbol_queries::{SymbolKind, callables_at};
use vlie_salsa::{Language, TestDb};

#[test]
fn local_and_anonymous_method_calls_belong_to_their_own_caller() {
    for (language, source) in [
        (
            Language::Java,
            "interface Task { void run(); } class A { static void leaf() {} void outer() { A.leaf(); class Local { void inside() { A.leaf(); } } Task task = new Task() { public void run() { A.leaf(); } }; Local local = new Local(); local.inside(); } }",
        ),
        (
            Language::Kotlin,
            "interface Task { fun run() }\nfun leaf() {}\nfun outer() { leaf(); class Local { fun inside() { leaf() } }; val task = object : Task { override fun run() { leaf() } }; val local = Local(); local.inside() }",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let at = |needle: &str| TextSize::of(&source[..source.find(needle).unwrap()]);
        let leaf = callables_at(db.db(), file, at("leaf()"));
        let outer = callables_at(db.db(), file, at("outer()"));
        assert_eq!(leaf.len(), 1);
        assert_eq!(outer.len(), 1);
        let (leaf, outer) = (leaf[0], outer[0]);
        let incoming = incoming_calls(db.db(), &leaf);
        assert_eq!(
            incoming
                .iter()
                .map(|call| call.item.name.as_str())
                .collect::<Vec<_>>(),
            ["outer", "inside", "run"],
            "{language:?}: {incoming:?}",
        );
        let outer_calls = outgoing_calls(db.db(), &outer);
        let direct_leaf = outer_calls
            .iter()
            .find(|call| call.item.name == "leaf")
            .unwrap();
        assert_eq!(direct_leaf.from_ranges, incoming[0].from_ranges);
        assert_eq!(direct_leaf.from_ranges.len(), 1);
        assert!(outer_calls.iter().any(|call| call.item.name == "inside"));
        for caller in &incoming[1..] {
            let item = &caller.item;
            assert_eq!(item.kind, SymbolKind::Method);
            assert!(item.symbol.is_none());
            let Destination::Workspace(target) = &item.target else {
                panic!("expected source caller")
            };
            assert_eq!(&source[target.focus_range], item.name.as_str());
            let symbol =
                body_callable_at(db.db(), file, target.focus_range.start(), item.kind).unwrap();
            assert_eq!(&callable_item(db.db(), &symbol).unwrap(), item);
            assert!(
                body_callable_at(db.db(), file, target.focus_range.start(), SymbolKind::Field)
                    .is_none()
            );
            assert!(
                body_callable_at(
                    db.db(),
                    file,
                    target.focus_range.start() + TextSize::from(1),
                    item.kind
                )
                .is_none()
            );
            let outgoing = outgoing_calls(db.db(), &symbol);
            assert_eq!(outgoing.len(), 1);
            assert_eq!(outgoing[0].item.name, "leaf");
            assert_eq!(outgoing[0].from_ranges, caller.from_ranges);
        }
    }
}

#[test]
fn local_java_constructors_and_field_initializers_get_distinct_hierarchy_items() {
    let source = "class A { static int seed() { return 1; } void outer() { class Local { int value = A.seed(); Local(int n) { A.seed(); } } Local item = new Local(1); } }";
    let mut db = TestDb::new();
    let file = db.add_java(source).0;
    db.seal_workspace();
    let seed = callables_at(
        db.db(),
        file,
        TextSize::of(&source[..source.find("seed()").unwrap()]),
    )[0];
    let outer = callables_at(
        db.db(),
        file,
        TextSize::of(&source[..source.find("outer()").unwrap()]),
    )[0];
    let incoming = incoming_calls(db.db(), &seed);
    assert_eq!(
        incoming
            .iter()
            .map(|call| (call.item.name.as_str(), call.item.kind))
            .collect::<Vec<_>>(),
        [
            ("value", SymbolKind::Field),
            ("Local", SymbolKind::Constructor)
        ]
    );
    for call in &incoming {
        let Destination::Workspace(target) = &call.item.target else {
            panic!("expected source target")
        };
        assert_eq!(&source[target.focus_range], call.item.name.as_str());
        let symbol =
            body_callable_at(db.db(), file, target.focus_range.start(), call.item.kind).unwrap();
        let calls = outgoing_calls(db.db(), &symbol);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].item.name, "seed");
        assert_eq!(calls[0].from_ranges, call.from_ranges);
    }
    let outer_calls = outgoing_calls(db.db(), &outer);
    assert!(outer_calls.iter().all(|call| call.item.name != "seed"));
    let constructor = outer_calls
        .iter()
        .find(|call| call.item.kind == SymbolKind::Constructor)
        .unwrap();
    assert_eq!(constructor.item, incoming[1].item);
    let at = constructor.from_ranges[0].start();
    let targets = definition(db.db(), file, at);
    assert!(targets.contains(&constructor.item.target), "{targets:?}");
}

#[test]
fn kotlin_local_property_accessors_are_callers_and_keep_the_property_selection() {
    let source = "fun seed(): Int = 1\nfun outer() { class Local { val number: Int get() = seed() }; val local = Local(); local.number }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(source).0;
    db.seal_workspace();
    let seed = callables_at(
        db.db(),
        file,
        TextSize::of(&source[..source.find("seed()").unwrap()]),
    )[0];
    let incoming = incoming_calls(db.db(), &seed);
    assert_eq!(incoming.len(), 1, "{incoming:?}");
    assert_eq!(incoming[0].item.name, "number");
    assert_eq!(incoming[0].item.kind, SymbolKind::Property);
    let Destination::Workspace(target) = &incoming[0].item.target else {
        panic!("expected workspace property")
    };
    assert_eq!(&source[target.focus_range], "number");
    let property = body_callable_at(
        db.db(),
        file,
        target.focus_range.start(),
        SymbolKind::Property,
    )
    .unwrap();
    let outgoing = outgoing_calls(db.db(), &property);
    assert_eq!(outgoing.len(), 1);
    assert_eq!(outgoing[0].item.name, "seed");
    assert_eq!(outgoing[0].from_ranges, incoming[0].from_ranges);
    let users = incoming_calls(db.db(), &property);
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].item.name, "outer");
    assert_eq!(&source[users[0].from_ranges[0]], "number");
}

#[test]
fn lambda_and_argument_calls_still_belong_to_the_enclosing_callable() {
    for (language, source) in [
        (
            Language::Java,
            "interface Job { void run(); } class A { void leaf() {} void take(Job job) {} void outer() { take(() -> leaf()); } }",
        ),
        (
            Language::Kotlin,
            "fun leaf() {}\nfun take(job: () -> Unit) {}\nfun outer() { take { leaf() } }",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let symbol = |name: &str| {
            callables_at(
                db.db(),
                file,
                TextSize::of(&source[..source.find(name).unwrap()]),
            )[0]
        };
        let leaf = symbol("leaf()");
        let outer = symbol("outer()");
        let incoming = incoming_calls(db.db(), &leaf);
        assert_eq!(incoming.len(), 1);
        assert_eq!(incoming[0].item.name, "outer");
        let outgoing = outgoing_calls(db.db(), &outer);
        assert_eq!(
            outgoing
                .iter()
                .map(|call| call.item.name.as_str())
                .collect::<Vec<_>>(),
            ["take", "leaf"]
        );
        assert_eq!(outgoing[1].from_ranges, incoming[0].from_ranges);
    }
}

#[test]
fn local_class_initialization_has_its_own_caller_and_default_constructor_selection() {
    for (language, source) in [
        (
            Language::Java,
            "class A { static void seed() {} void outer() { class Local { { A.seed(); } } Local item = new Local(); } }",
        ),
        (
            Language::Kotlin,
            "fun seed() {}\nfun outer() { class Local(value: Int) { init { seed() } }; val item = Local(1) }",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let symbol = |name: &str| {
            callables_at(
                db.db(),
                file,
                TextSize::of(&source[..source.find(name).unwrap()]),
            )[0]
        };
        let seed = symbol("seed()");
        let outer = symbol("outer()");
        let incoming = incoming_calls(db.db(), &seed);
        assert_eq!(incoming.len(), 1, "{language:?}: {incoming:?}");
        let caller = &incoming[0];
        assert_eq!(
            (caller.item.name.as_str(), caller.item.kind),
            ("Local", SymbolKind::Class)
        );
        assert!(caller.item.symbol.is_none());
        let Destination::Workspace(target) = &caller.item.target else {
            panic!("expected local class")
        };
        let class =
            body_callable_at(db.db(), file, target.focus_range.start(), SymbolKind::Class).unwrap();
        let own = outgoing_calls(db.db(), &class);
        assert_eq!(own.len(), 1);
        assert_eq!(own[0].item.name, "seed");
        assert_eq!(own[0].from_ranges, caller.from_ranges);
        let outgoing = outgoing_calls(db.db(), &outer);
        assert!(outgoing.iter().all(|call| call.item.name != "seed"));
        // The resolver represents Java's implicit default constructor as
        // its class type, with no constructor member. Kotlin's written
        // primary constructor has a member but shares the class's focus.
        if language == Language::Java {
            continue;
        }
        let constructor = outgoing
            .iter()
            .find(|call| call.item.kind == SymbolKind::Constructor)
            .unwrap_or_else(|| panic!("{language:?}: {outgoing:?}"));
        let Destination::Workspace(selection) = &constructor.item.target else {
            panic!("expected local constructor")
        };
        assert_eq!(selection.focus_range, target.focus_range);
        let constructor = body_callable_at(
            db.db(),
            file,
            selection.focus_range.start(),
            SymbolKind::Constructor,
        )
        .unwrap();
        assert!(matches!(
            constructor,
            vlie_hir_queries::DefKind::Constructor(_)
        ));
        assert!(constructor != class);
    }
}

#[test]
fn java_multi_field_initializers_are_attributed_to_each_declarator() {
    let source = "class A { static int seed() { return 1; } int first = seed(), second = seed(); void outer() { class Local { int left = A.seed(), right = A.seed(); } } }";
    let mut db = TestDb::new();
    let file = db.add_java(source).0;
    db.seal_workspace();
    let seed = callables_at(
        db.db(),
        file,
        TextSize::of(&source[..source.find("seed()").unwrap()]),
    )[0];
    let calls = incoming_calls(db.db(), &seed);
    assert_eq!(
        calls
            .iter()
            .map(|call| call.item.name.as_str())
            .collect::<Vec<_>>(),
        ["first", "second", "left", "right"],
        "{calls:?}"
    );
    for (call, name) in calls.iter().zip(["first", "second", "left", "right"]) {
        assert_eq!(call.item.kind, SymbolKind::Field);
        assert_eq!(call.from_ranges.len(), 1);
        assert_eq!(&source[call.from_ranges[0]], "seed");
        let Destination::Workspace(target) = &call.item.target else {
            panic!("expected field")
        };
        assert_eq!(&source[target.focus_range], name);
        let symbol = if let Some(symbol) = &call.item.symbol {
            symbol.resolve(db.db()).unwrap()
        } else {
            body_callable_at(db.db(), file, target.focus_range.start(), SymbolKind::Field).unwrap()
        };
        let outgoing = outgoing_calls(db.db(), &symbol);
        assert_eq!(outgoing.len(), 1);
        assert_eq!(outgoing[0].item.name, "seed");
        assert_eq!(outgoing[0].from_ranges, call.from_ranges);
    }
}

#[test]
fn explicit_kotlin_local_secondary_constructor_keeps_its_own_selection() {
    let source = "fun seed() {}\nfun outer() { class Local(val value: Int) { constructor(): this(1) { seed() } }; val local = Local() }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(source).0;
    db.seal_workspace();
    let seed = callables_at(
        db.db(),
        file,
        TextSize::of(&source[..source.find("seed()").unwrap()]),
    )[0];
    let incoming = incoming_calls(db.db(), &seed);
    assert_eq!(incoming.len(), 1, "{incoming:?}");
    let constructor = &incoming[0].item;
    assert_eq!(constructor.kind, SymbolKind::Constructor);
    assert_eq!(constructor.name, "Local");
    assert!(constructor.symbol.is_none());
    let Destination::Workspace(target) = &constructor.target else {
        panic!("expected local constructor")
    };
    assert_eq!(&source[target.focus_range], "constructor");
    let symbol = body_callable_at(
        db.db(),
        file,
        target.focus_range.start(),
        SymbolKind::Constructor,
    )
    .unwrap();
    let outgoing = outgoing_calls(db.db(), &symbol);
    let call = outgoing
        .iter()
        .find(|call| call.item.name == "seed")
        .unwrap();
    assert_eq!(call.from_ranges, incoming[0].from_ranges);
    let callers = incoming_calls(db.db(), &symbol);
    assert_eq!(callers.len(), 1, "{callers:?}");
    assert_eq!(callers[0].item.name, "outer");
    assert_eq!(&source[callers[0].from_ranges[0]], "Local");
    let destinations = definition(db.db(), file, callers[0].from_ranges[0].start());
    assert!(
        destinations.contains(&constructor.target),
        "{destinations:?}"
    );
}
#[test]
fn synthesized_local_record_accessor_round_trips_at_its_component_selection() {
    let source = "class A { void outer() { record Point(int x) {} Point point = new Point(1); int n = point.x(); } }";
    let mut db = TestDb::new();
    let file = db.add_java(source).0;
    db.seal_workspace();
    let at = |needle: &str| TextSize::of(&source[..source.find(needle).unwrap()]);
    let outer = callables_at(db.db(), file, at("outer()"))[0];
    let calls = outgoing_calls(db.db(), &outer);
    let accessor = calls.iter().find(|call| call.item.name == "x").unwrap();
    assert_eq!(accessor.item.kind, SymbolKind::Method);
    assert!(accessor.item.symbol.is_none());
    let Destination::Workspace(target) = &accessor.item.target else {
        panic!("expected record component")
    };
    assert_eq!(target.focus_range.start(), at("x)"));
    assert_eq!(&source[target.focus_range], "x");
    let field =
        body_callable_at(db.db(), file, target.focus_range.start(), SymbolKind::Field).unwrap();
    let method = body_callable_at(
        db.db(),
        file,
        target.focus_range.start(),
        SymbolKind::Method,
    )
    .unwrap();
    assert!(matches!(field, vlie_hir_queries::DefKind::Field(_)));
    assert!(matches!(method, vlie_hir_queries::DefKind::Function(_)));
    assert!(method != field);
    assert!(outgoing_calls(db.db(), &method).is_empty());
    let callers = incoming_calls(db.db(), &method);
    assert_eq!(callers.len(), 1);
    assert_eq!(callers[0].item.name, "outer");
    assert_eq!(callers[0].from_ranges, accessor.from_ranges);
    let destinations = definition(db.db(), file, accessor.from_ranges[0].start());
    assert_eq!(
        destinations.as_slice(),
        std::slice::from_ref(&accessor.item.target)
    );
}

#[test]
fn local_kotlin_functions_own_calls_and_round_trip_their_binding_identity() {
    let source = "fun leaf() {}\nfun outer() { fun local() { leaf(); fun nested() { leaf() }; nested() }; val lambda: () -> Unit = { leaf() }; local(); lambda() }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(source).0;
    db.seal_workspace();
    let at = |needle: &str| TextSize::of(&source[..source.find(needle).unwrap()]);
    let leaf = callables_at(db.db(), file, at("leaf()"))[0];
    let outer = callables_at(db.db(), file, at("outer()"))[0];
    let callers = incoming_calls(db.db(), &leaf);
    assert_eq!(
        callers
            .iter()
            .map(|call| call.item.name.as_str())
            .collect::<Vec<_>>(),
        ["local", "nested", "outer"],
        "{callers:?}"
    );
    for caller in &callers[..2] {
        assert_eq!(caller.item.kind, SymbolKind::Function);
        assert!(caller.item.symbol.is_none());
        let Destination::Workspace(target) = &caller.item.target else {
            panic!("expected local function declaration")
        };
        assert_eq!(&source[target.focus_range], caller.item.name.as_str());
        let symbol =
            body_callable_at(db.db(), file, target.focus_range.start(), caller.item.kind).unwrap();
        assert!(matches!(symbol, vlie_hir_queries::DefKind::Local { .. }));
        assert!(callables_at(db.db(), file, target.focus_range.start()).as_slice() == [symbol]);
        assert!(
            body_callable_at(
                db.db(),
                file,
                target.focus_range.start(),
                SymbolKind::Method
            )
            .is_none()
        );
        let outgoing = outgoing_calls(db.db(), &symbol);
        let direct = outgoing
            .iter()
            .find(|call| call.item.name == "leaf")
            .unwrap();
        assert_eq!(direct.from_ranges, caller.from_ranges);
        assert_eq!(direct.from_ranges.len(), 1);
        let users = incoming_calls(db.db(), &symbol);
        assert_eq!(users.len(), 1);
        let expected = if caller.item.name == "local" {
            "outer"
        } else {
            "local"
        };
        assert_eq!(users[0].item.name, expected);
        if caller.item.name == "local" {
            assert!(outgoing.iter().any(|call| call.item.name == "nested"));
        }
    }
    let outer_calls = outgoing_calls(db.db(), &outer);
    assert_eq!(
        outer_calls
            .iter()
            .map(|call| call.item.name.as_str())
            .collect::<Vec<_>>(),
        ["leaf", "local"]
    );
    assert_eq!(outer_calls[0].from_ranges, callers[2].from_ranges);
    assert_eq!(outer_calls[0].from_ranges.len(), 1);
    // A named variable of function type is still a local binding, and
    // choosing it at its call doesn't produce a declared-function item.
    let call = TextSize::of(&source[..source.rfind("lambda()").unwrap()]);
    assert!(callables_at(db.db(), file, call).is_empty());
}

#[test]
fn local_enum_constant_arguments_and_anonymous_method_bodies_have_distinct_callers() {
    let source = "class A { static int seed() { return 1; } void outer() { enum Local { ONE(A.seed()), TWO(A.seed()) { int fromBody() { return A.seed(); } }; Local(int n) {} } } }";
    let mut db = TestDb::new();
    let file = db.add_java(source).0;
    db.seal_workspace();
    let at = |needle: &str| TextSize::of(&source[..source.find(needle).unwrap()]);
    let seed = callables_at(db.db(), file, at("seed()"))[0];
    let outer = callables_at(db.db(), file, at("outer()"))[0];
    let callers = incoming_calls(db.db(), &seed);
    assert_eq!(
        callers
            .iter()
            .map(|call| (call.item.name.as_str(), call.item.kind))
            .collect::<Vec<_>>(),
        [
            ("ONE", SymbolKind::EnumConstant),
            ("TWO", SymbolKind::EnumConstant),
            ("fromBody", SymbolKind::Method)
        ],
        "{callers:?}"
    );
    for caller in &callers {
        assert_eq!(caller.from_ranges.len(), 1, "{caller:?}");
        assert_eq!(&source[caller.from_ranges[0]], "seed");
        assert!(caller.item.symbol.is_none());
        let Destination::Workspace(target) = &caller.item.target else {
            panic!("expected source caller")
        };
        assert_eq!(&source[target.focus_range], caller.item.name.as_str());
        let symbol =
            body_callable_at(db.db(), file, target.focus_range.start(), caller.item.kind).unwrap();
        let outgoing = outgoing_calls(db.db(), &symbol);
        assert_eq!(outgoing.len(), 1);
        assert_eq!(outgoing[0].item.name, "seed");
        assert_eq!(outgoing[0].from_ranges, caller.from_ranges);
    }
    assert!(
        outgoing_calls(db.db(), &outer)
            .iter()
            .all(|call| call.item.name != "seed")
    );
}

#[test]
fn local_and_anonymous_property_initializers_and_delegates_own_their_calls() {
    let source = "fun leaf(): Int = 1\nfun delegate(): Lazy<Int> = lazy { 1 }\nfun outer() { class Local { val number = leaf(); val delegated by delegate(); init { leaf() } }; val a = Local(); val b = object { val number = leaf(); val delegated by delegate() } }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(source).0;
    db.add_kotlin("package kotlin\ninterface Lazy<T> { operator fun getValue(thisRef: Any?, property: Any?): T }\nfun <T> lazy(block: () -> T): Lazy<T> = TODO()");
    db.seal_workspace();
    for (callee, property, count) in [("leaf", "number", 3), ("delegate", "delegated", 2)] {
        let at = TextSize::of(&source[..source.find(callee).unwrap()]);
        let target = callables_at(db.db(), file, at)[0];
        let incoming = incoming_calls(db.db(), &target);
        assert_eq!(incoming.len(), count, "{incoming:?}");
        let properties = incoming
            .iter()
            .filter(|call| call.item.name == property)
            .collect::<Vec<_>>();
        assert_eq!(properties.len(), 2);
        for call in properties {
            let Destination::Workspace(location) = &call.item.target else {
                panic!("workspace property");
            };
            let symbol = body_callable_at(
                db.db(),
                file,
                location.focus_range.start(),
                SymbolKind::Property,
            )
            .unwrap();
            let outgoing = outgoing_calls(db.db(), &symbol);
            assert!(
                outgoing
                    .iter()
                    .any(|out| out.item.name == callee && out.from_ranges == call.from_ranges),
                "{outgoing:?}"
            );
        }
        if callee == "leaf" {
            assert!(incoming.iter().any(|call| call.item.name == "Local"));
        }
    }
}
