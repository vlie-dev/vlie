// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The walks over a long chain of supertypes: the stack they use, the work
//! that the classes of one chain share, and what an edit recomputes.

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_declaration_index::{ClassViewKey, ViewDependence, resolve_type_id};
use vlie_inference_bodies::override_table;
use vlie_salsa::{Db, Language, SourceFile, TestDb, TypeId};
use vlie_type_hierarchy::supertypes::{
    parameterized_supertypes, supertypes_resolved, view_matters,
};
use vlie_type_model::{Nullability, Type, TypeKind};

/// The classes `C0` to `C<length>`, each one extending the one before.
/// `rooted` is what the header of `C0` adds to its name.
fn chain(language: Language, length: usize, rooted: &str) -> String {
    let mut source = match language {
        Language::Java => format!("package p;\nclass C0 {rooted} {{}}\n"),
        _ => format!("package p\nopen class C0 {rooted}\n"),
    };
    for index in 1..=length {
        let below = index - 1;
        source += &match language {
            Language::Java => format!("class C{index} extends C{below} {{}}\n"),
            _ => format!("open class C{index} : C{below}()\n"),
        };
    }
    source
}

fn open(language: Language, source: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    let (file, _) = db.add_file_lang(source, language);
    db.seal_workspace();
    (db, file)
}

fn class<'db>(db: &'db dyn Db, name: &str) -> TypeId<'db> {
    resolve_type_id(db, "p", name).unwrap_or_else(|| panic!("no class {name}"))
}

/// The names of the supertypes of the class `name`, nearest first.
fn supertypes(db: &dyn Db, file: SourceFile, name: &str) -> Vec<String> {
    let ty = Type::new(
        db,
        TypeKind::Applied {
            base: class(db, name),
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    parameterized_supertypes(db, ClassViewKey::of_file(db, file.file_id(db)), ty)
        .iter()
        .map(|ty| match ty.kind(db) {
            TypeKind::Applied { base, .. } => base.fqn(db).display(),
            other => panic!("{other:?}"),
        })
        .collect()
}

/// Run `test` with much less stack than the analysis has.
fn with_small_stack(test: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(test)
        .unwrap()
        .join()
        .unwrap();
}

const STACK: usize = 1 << 20;
const LONG: usize = 400;

fn walks_a_long_chain(language: Language) {
    with_small_stack(move || {
        let (mut db, file) = open(language, &chain(language, LONG, ""));
        let top = format!("C{LONG}");
        assert_eq!(
            view_matters(db.db(), class(db.db(), &top)),
            ViewDependence::None
        );
        let names = supertypes(db.db(), file, &top);
        let expected: Vec<_> = (0..LONG).rev().map(|index| format!("p.C{index}")).collect();
        assert_eq!(names[..LONG], expected);

        // An edit makes Salsa verify the answers along the same chain.
        let rooted = match language {
            Language::Java => "implements Runnable",
            _ => ": Runnable",
        };
        db.set_file_text(file, &chain(language, LONG, rooted));
        let db = db.db();
        assert_eq!(view_matters(db, class(db, &top)), ViewDependence::None);
        assert_eq!(supertypes(db, file, &top)[..LONG], expected);
        let view = ClassViewKey::of_file(db, file.file_id(db));
        assert!(
            !supertypes_resolved(db, view, class(db, &top)),
            "no JDK is there"
        );
    });
}

#[test]
fn a_long_chain_of_kotlin_classes_needs_no_more_stack() {
    walks_a_long_chain(Language::Kotlin);
}

#[test]
fn a_long_chain_of_java_classes_needs_no_more_stack() {
    walks_a_long_chain(Language::Java);
}

#[test]
fn the_members_of_a_long_chain_are_read_on_a_small_stack() {
    with_small_stack(|| {
        let source = chain(Language::Kotlin, 100, "{ open fun f() {} }")
            + "class Last : C100() { override fun f() {} }";
        let (db, file) = open(Language::Kotlin, &source);
        let db = db.db();
        let view = ClassViewKey::of_file(db, file.file_id(db));
        let table = override_table(db, view, class(db, "Last"));
        assert!(table.complete);
        let overridden: Vec<_> = table.overrides[0]
            .overridden
            .iter()
            .map(|&position| table.inherited[position].owner_name(db).to_string())
            .collect();
        assert_eq!(overridden, ["C0"]);
    });
}

#[test]
fn the_nearest_override_of_a_chain_is_the_one_overridden() {
    let source = "package p
        open class A { open fun f() {}  open fun g() {} }
        open class B : A() { override fun f() {} }
        interface I { fun f()  fun g() {} }
        interface J : I { override fun f() }
        class C : B(), J { override fun f() {}  override fun g() {} }";
    let (db, file) = open(Language::Kotlin, source);
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let table = override_table(db, view, class(db, "C"));
    let owners = |member: usize| {
        let mut owners: Vec<_> = table.overrides[member]
            .overridden
            .iter()
            .map(|&position| table.inherited[position].owner_name(db).to_string())
            .collect();
        owners.sort();
        owners
    };
    assert_eq!(owners(0), ["B", "J"]);
    assert_eq!(owners(1), ["A", "I"]);
}

#[test]
fn classes_of_a_cycle_have_each_other_as_supertypes() {
    let source = "package p
        open class A : C()
        open class B : A()
        open class C : B()
        class D : B()";
    let (db, file) = open(Language::Kotlin, source);
    let db = db.db();
    for (name, expected) in [
        ("A", ["p.C", "p.B", "p.A"]),
        ("B", ["p.A", "p.C", "p.B"]),
        ("C", ["p.B", "p.A", "p.C"]),
        ("D", ["p.B", "p.A", "p.C"]),
    ] {
        assert_eq!(
            view_matters(db, class(db, name)),
            ViewDependence::None,
            "{name}"
        );
        assert_eq!(supertypes(db, file, name)[..3], expected, "{name}");
    }
}

/// How many queries named `query` were executed while `logs` was open.
fn runs(logs: &Mutex<Option<Vec<String>>>, query: &str) -> usize {
    let executed = logs.lock().take().unwrap_or_default();
    executed
        .iter()
        .filter(|entry| entry.contains(query))
        .count()
}

/// Each class reads what the class above it reads, so a walk of its own to
/// the end of the chain for each would make the work quadratic.
#[test]
fn the_classes_of_a_chain_share_what_is_above_them() {
    let logs = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(Arc::clone(&logs));
    let source = chain(Language::Kotlin, LONG, "");
    let (file, _) = db.add_kotlin(&source);
    db.seal_workspace();
    let ask_all = |db: &TestDb| {
        for index in 0..=LONG {
            view_matters(db.db(), class(db.db(), &format!("C{index}")));
        }
    };
    *logs.lock() = Some(Vec::new());
    ask_all(&db);
    let blocks = runs(&logs, "view_block(");
    assert!((1..LONG / 8).contains(&blocks), "{blocks} shared blocks");

    // Nothing that a supertype list depends on changes here.
    db.set_file_text(file, &format!("{source}// a comment\n"));
    *logs.lock() = Some(Vec::new());
    ask_all(&db);
    assert_eq!(runs(&logs, "view_block("), 0);
}

/// The classes of a cycle depend on each other, and still none is asked again
/// for what it was asked before.
#[test]
fn each_class_of_a_long_cycle_is_asked_once() {
    let logs = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(Arc::clone(&logs));
    let source = chain(Language::Kotlin, LONG, &format!(": C{LONG}()"));
    let (file, _) = db.add_kotlin(&source);
    db.seal_workspace();
    *logs.lock() = Some(Vec::new());
    for index in 0..=LONG {
        let class = class(db.db(), &format!("C{index}"));
        assert_eq!(view_matters(db.db(), class), ViewDependence::None);
    }
    assert_eq!(runs(&logs, "view_matters("), LONG + 1);
    assert_eq!(supertypes(db.db(), file, "C0")[LONG], "p.C0");
}
