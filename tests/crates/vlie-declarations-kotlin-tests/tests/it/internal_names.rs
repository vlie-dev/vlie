// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The names `internal` members of a Kotlin source have in its class file,
//! which an override takes from the member it overrides, found through the
//! resolved supertypes (REQ-6216).

use std::collections::BTreeMap;
use std::sync::Arc;

use salsa::Setter;
use vlie_declarations_kotlin::jvm_projection::jvm_projection;
use vlie_item_tree::{ClassItem, Item, ItemTree, MemberItem, Visibility};
use vlie_salsa::{Compilation, CompilationId, Db, FileCompilations, KotlincOptions, TestDb};

// The projection resolves through the entry this crate submits.
use vlie_name_resolution as _;

fn class<'a>(tree: &'a ItemTree, name: &str) -> &'a ClassItem {
    tree.items
        .iter()
        .find_map(|item| match item {
            Item::Class(c) if c.name.as_ref().is_some_and(|n| n.as_str() == name) => Some(c),
            _ => None,
        })
        .expect("the class")
}

fn member_names(class: &ClassItem) -> Vec<String> {
    class
        .members
        .iter()
        .filter_map(|m| match m {
            MemberItem::Method(f) => Some(format!("{}()", f.name)),
            MemberItem::Field(f) => Some(f.name.to_string()),
            MemberItem::Nested(c) => c.name.as_ref().map(|n| format!("class {n}")),
            _ => None,
        })
        .collect()
}

#[test]
fn internal_names_follow_the_owning_compilation() {
    let mut fixture = TestDb::new();
    let (file, file_id) = fixture.add_kotlin(
        r#"class Sample(internal var count: Int) {
            internal fun echo(): Int = count
            @PublishedApi internal fun api(): Int = 0
            @JvmName("named") internal fun renamed(): Int = 0
            var publicProperty: Int = 0
                internal set
            @JvmField internal val field: Int = 0
        }
        open class Base {
            internal open fun read(): Int = 0
            internal open var size: Int = 0
            open var restricted: Int = 0
                internal set
            open fun read(x: Int): Any = x
            internal open fun select(x: String): Int = 0
            open fun select(x: Int): Int = 0
            internal open fun String.ext(): Int = 0
            open fun Int.ext(): Int = 0
            context(x: String) internal open fun contextRead(): Int = 0
            context(x: Int) open fun contextRead(): Int = 0
        }
        open class Derived : Base() {
            override fun read(): Int = 1
            override fun read(x: Int): String = "x"
            override var size: Int = 1
            override var restricted: Int = 1
            override fun select(x: Int): Int = x
            override fun select(x: String): Int = 0
            override fun Int.ext(): Int = 0
            override fun String.ext(): Int = 0
            context(x: Int) override fun contextRead(): Int = 0
            context(x: String) override fun contextRead(): Int = 0
        }
        class Written : Base() {
            public override var restricted: Int = 1
        }
        class Leaf : Derived() {
            override var restricted: Int = 2
        }
        open class Reverse {
            open fun read(x: Int): Any = x
            internal open fun read(): Int = 0
            open fun select(x: Int): Int = 0
            internal open fun select(x: String): Int = 0
        }
        class ReverseDerived : Reverse() {
            override fun read(): Int = 1
            override fun read(x: Int): String = "x"
            override fun select(x: Int): Int = x
            override fun select(x: String): Int = 0
        }
        open class GenericBase<T> {
            open fun choose(x: Int): Int = 0
            internal open fun choose(x: T): Int = 0
        }
        class GenericDerived : GenericBase<Long>() {
            override fun choose(x: Long): Int = 0
            override fun choose(x: Int): Int = 0
        }
        interface Visible { fun shared(): Int }
        open class InternalBase { internal open fun shared(): Int = 0 }
        class PublicDerived : InternalBase(), Visible {
            override fun shared(): Int = 0
        }
        internal fun top(): Int = 0"#,
    );
    fixture.seal_workspace();
    let id = CompilationId {
        module: "core-project".into(),
        name: "main".into(),
    };
    let compilations = |module: &str| {
        BTreeMap::from([(
            id.clone(),
            Compilation {
                kotlinc: Some(Arc::new(KotlincOptions::parse(&[format!(
                    "-module-name={module}"
                )]))),
                ..Default::default()
            },
        )])
    };
    let names = |db: &dyn Db| {
        let view = jvm_projection(db, file);
        member_names(class(&view.tree, "Sample"))
    };
    assert_eq!(jvm_projection(fixture.db(), file).module_name, None);
    let unknown = names(fixture.db());
    assert!(unknown.contains(&"echo()".to_owned()), "{unknown:?}");
    assert!(unknown.contains(&"getCount()".to_owned()));
    let table = FileCompilations::builder(
        BTreeMap::from([(file_id, id.clone())]),
        compilations("core-lib.é$foo"),
    )
    .new(fixture.db());
    fixture.db_mut().set_file_compilations(table);
    assert_eq!(
        jvm_projection(fixture.db(), file).module_name.as_deref(),
        Some("core_lib_é_foo")
    );
    let known = names(fixture.db());
    for name in [
        "echo$core_lib_é_foo()",
        "getCount$core_lib_é_foo()",
        "setCount$core_lib_é_foo()",
        "api()",
        "named()",
        "getPublicProperty()",
        "setPublicProperty$core_lib_é_foo()",
        "field",
    ] {
        assert!(
            known.contains(&name.to_owned()),
            "missing {name}: {known:?}"
        );
    }
    assert!(!known.contains(&"echo()".to_owned()));
    assert!(!known.contains(&"getCount()".to_owned()));
    assert!(!known.contains(&"field$core_lib_é_foo".to_owned()));
    let facade = jvm_projection(fixture.db(), file);
    let derived = member_names(class(&facade.tree, "Derived"));
    for name in [
        "read$core_lib_é_foo()",
        "getSize$core_lib_é_foo()",
        "setSize$core_lib_é_foo()",
    ] {
        assert!(
            derived.contains(&name.to_owned()),
            "missing {name}: {derived:?}"
        );
    }
    for owner in ["Derived", "ReverseDerived"] {
        let methods: Vec<_> = class(&facade.tree, owner)
            .members
            .iter()
            .filter_map(|member| match member {
                MemberItem::Method(f)
                    if f.name.as_str().starts_with("read")
                        || f.name.as_str().starts_with("select") =>
                {
                    Some((f.name.as_str(), f.params.len(), f.visibility))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            methods,
            [
                ("read$core_lib_é_foo", 0, Visibility::Public),
                ("read", 1, Visibility::Public),
                ("select", 1, Visibility::Public),
                ("select$core_lib_é_foo", 1, Visibility::Public)
            ],
            "{owner}"
        );
    }
    // A substituted supertype parameter identifies the internal overload;
    // a public declaration on another supertype path widens visibility.
    let generic = member_names(class(&facade.tree, "GenericDerived"));
    assert!(
        generic.contains(&"choose$core_lib_é_foo()".to_owned()),
        "{generic:?}"
    );
    assert!(generic.contains(&"choose()".to_owned()), "{generic:?}");
    let public = member_names(class(&facade.tree, "PublicDerived"));
    assert!(public.contains(&"shared()".to_owned()), "{public:?}");
    assert!(
        !public.contains(&"shared$core_lib_é_foo()".to_owned()),
        "{public:?}"
    );
    let extension_and_context: Vec<_> = class(&facade.tree, "Derived")
        .members
        .iter()
        .filter_map(|member| match member {
            MemberItem::Method(f)
                if f.name.as_str().starts_with("ext")
                    || f.name.as_str().starts_with("contextRead") =>
            {
                Some(f.name.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        extension_and_context,
        [
            "ext",
            "ext$core_lib_é_foo",
            "contextRead",
            "contextRead$core_lib_é_foo"
        ]
    );
    for owner in ["Derived", "Leaf"] {
        let members = member_names(class(&facade.tree, owner));
        assert!(
            members.contains(&"getRestricted()".to_owned()),
            "{members:?}"
        );
        assert!(
            members.contains(&"setRestricted$core_lib_é_foo()".to_owned()),
            "{members:?}"
        );
        assert!(
            !members.contains(&"setRestricted()".to_owned()),
            "{members:?}"
        );
    }
    // A property that writes its visibility gives it to its setter.
    let written = member_names(class(&facade.tree, "Written"));
    assert!(
        written.contains(&"setRestricted()".to_owned()),
        "{written:?}"
    );
    assert!(facade.tree.items.iter().any(|item| matches!(item,
        Item::Class(c) if c.members.iter().any(|m| matches!(m,
            MemberItem::Method(f) if f.name.as_str() == "top")))));

    table
        .set_compilations(fixture.db_mut())
        .to(compilations("next"));
    let changed = names(fixture.db());
    assert!(changed.contains(&"echo$next()".to_owned()), "{changed:?}");
    assert!(!changed.contains(&"echo$core_lib_é_foo()".to_owned()));
}
