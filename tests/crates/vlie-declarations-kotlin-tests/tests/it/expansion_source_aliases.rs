// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What each form of type in a source typealias resolves to where the alias is
//! declared, and when an edit expands the alias again.

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_declarations_kotlin::{AliasError, ExpandedAliasType};
use vlie_item_tree::Name;
use vlie_salsa::{DeclOrigin, TestDb};
use vlie_type_model::Nullability;

use crate::expansion_support::Aliases;

/// Each pair is an alias and the written form of its type.
fn assert_texts(aliases: &Aliases, rows: &[(&str, &str)]) {
    for (alias, expected) in rows {
        assert_eq!(aliases.text(alias), *expected, "{alias}");
    }
}

/// The type of an alias has the form that its declaration writes, with every
/// name resolved.
#[test]
fn each_form_of_type_resolves_in_place() {
    let aliases = Aliases::new(&["package p\n\
        annotation class Mark\n\
        class A\n\
        class Box<T>\n\
        typealias Class = A\n\
        typealias Maybe = A?\n\
        typealias Qualified = p.A\n\
        typealias Marked = @Mark A\n\
        typealias MarkedArgument = Box<@Mark A>\n\
        typealias Args = Box<Box<A>?>\n\
        typealias OutArg = Box<out A>\n\
        typealias InArg = Box<in A>\n\
        typealias StarArg = Box<*>\n\
        typealias Raw = Box\n\
        typealias Empty = () -> A\n\
        typealias Receiver = A.(Box<A>) -> Unit\n\
        typealias Context = context(A) (Box<A>) -> Unit\n\
        typealias Suspend = suspend A.() -> Unit\n\
        typealias MaybeFunction = ((A) -> A)?\n\
        typealias Result = () -> () -> A\n\
        typealias Parenthesized = (A)\n\
        typealias NonNull<T> = Box<T & Any>\n"]);
    assert_texts(
        &aliases,
        &[
            ("Class", "p.A"),
            ("Maybe", "p.A?"),
            ("Qualified", "p.A"),
            ("Marked", "p.A"),
            ("MarkedArgument", "p.Box<p.A>"),
            ("Args", "p.Box<p.Box<p.A>?>"),
            ("OutArg", "p.Box<out p.A>"),
            ("InArg", "p.Box<in p.A>"),
            ("StarArg", "p.Box<*>"),
            ("Raw", "p.Box"),
            ("Empty", "() -> p.A"),
            ("Receiver", "p.A.(p.Box<p.A>) -> kotlin.Unit"),
            ("Context", "context(p.A) (p.Box<p.A>) -> kotlin.Unit"),
            ("Suspend", "suspend p.A.() -> kotlin.Unit"),
            ("MaybeFunction", "((p.A) -> p.A)?"),
            ("Result", "() -> () -> p.A"),
            ("Parenthesized", "p.A"),
            ("NonNull", "p.Box<(T & Any)>"),
        ],
    );
}

/// A name that stands for nothing, or for more than one class, leaves an error
/// at its own place.
#[test]
fn a_name_without_one_meaning_is_an_error_at_its_place() {
    let aliases = Aliases::new(&[
        "package q\nclass Twin\nclass OnlyQ\n",
        "package r\nclass Twin\n",
        "package p\n\
         import q.*\n\
         import r.*\n\
         class A\n\
         class Box<T>\n\
         typealias Gone = Missing\n\
         typealias GoneMember = A.Missing\n\
         typealias GonePackage = nowhere.A\n\
         typealias GoneArgument = Box<Missing>\n\
         typealias GoneResult = (A) -> Missing\n\
         typealias Ambiguous = Twin\n\
         typealias Chosen = r.Twin\n\
         typealias Single = OnlyQ\n",
    ]);
    for alias in ["Gone", "GoneMember", "GonePackage", "Ambiguous"] {
        assert_eq!(
            aliases.body(alias).error_kind(),
            Some(AliasError::Unresolved),
            "{alias}"
        );
    }
    assert_texts(
        &aliases,
        &[
            ("GoneArgument", "p.Box<<error>>"),
            ("GoneResult", "(p.A) -> <error>"),
            ("Chosen", "r.Twin"),
            ("Single", "q.OnlyQ"),
        ],
    );
}

/// A parameter of the alias hides a class of the same name, and keeps its
/// position, its name and the nullability of the place.
#[test]
fn a_parameter_keeps_its_position_and_hides_a_class() {
    let aliases = Aliases::new(&["package p\n\
        class A\n\
        class T\n\
        typealias First<T, U> = T\n\
        typealias Second<T, U> = U?\n\
        typealias NoParameter = T\n\
        typealias Member<T> = p.T\n"]);
    let param = |index, name, nullable| ExpandedAliasType::AliasParam {
        index,
        name: Name::new(name),
        nullable,
    };
    assert_eq!(*aliases.body("First"), param(0, "T", Nullability::NotNull));
    assert_eq!(
        *aliases.body("Second"),
        param(1, "U", Nullability::Nullable)
    );
    assert_texts(&aliases, &[("NoParameter", "p.T"), ("Member", "p.T")]);
    assert!(
        matches!(
            *aliases.body("NoParameter"),
            ExpandedAliasType::Class { .. }
        ),
        "a class, not a parameter"
    );
    let declared = aliases.declaration("Second").type_params;
    assert_eq!(&*declared, [Name::new("T"), Name::new("U")]);
}

/// A nested alias is static: it sees the classes around it and not their type
/// parameters, while an inner class that it names is one of the class around.
#[test]
fn a_nested_alias_names_an_inner_class_of_the_class_around_it() {
    let aliases = Aliases::new(&["package p\n\
        class A\n\
        class Box<T>\n\
        class Outer<E> {\n\
            inner class Inner<U> {\n\
                inner class Deep\n\
            }\n\
            class Flat\n\
            typealias Own = Inner<A>\n\
            typealias OwnDeep = Inner<A>.Deep\n\
            typealias OwnFlat = Flat\n\
            typealias Captured = Box<E>\n\
            typealias Written = Outer<A>.Inner<A>\n\
            class Nested<E> : Outer<Box<E>>() {\n\
                typealias Inherited = Inner<A>\n\
            }\n\
        }\n"]);
    assert_texts(
        &aliases,
        &[
            ("Outer.Own", "p.Outer<E>.Inner<p.A>"),
            ("Outer.OwnDeep", "p.Outer<E>.Inner<p.A>.Deep"),
            ("Outer.OwnFlat", "p.Outer.Flat"),
            ("Outer.Captured", "p.Box<<error>>"),
            ("Outer.Written", "p.Outer<p.A>.Inner<p.A>"),
            ("Outer.Nested.Inherited", "p.Outer<p.Box<E>>.Inner<p.A>"),
        ],
    );
}

/// A parameter of the class around is the one of that class, by its position.
#[test]
fn an_implicit_enclosing_type_names_the_parameters_of_its_class() {
    let aliases = Aliases::new(&["package p\n\
        class Outer<D, E> {\n\
            inner class Inner\n\
            typealias Own = Inner\n\
        }\n"]);
    let body = aliases.body("Outer.Own");
    let ExpandedAliasType::Class {
        outer: Some(outer), ..
    } = body.as_ref()
    else {
        panic!("an inner class: {body:?}");
    };
    let ExpandedAliasType::Class { type_id, args, .. } = outer.as_ref() else {
        panic!("a class: {outer:?}");
    };
    let owners: Vec<_> = args
        .iter()
        .map(|arg| match arg {
            vlie_declarations_kotlin::ExpandedTypeArg::Invariant(ty) => match ty.as_ref() {
                ExpandedAliasType::EnclosingTypeParam {
                    owner, index, name, ..
                } => (*owner == *type_id, *index, name.to_string()),
                other => panic!("a parameter: {other:?}"),
            },
            other => panic!("an invariant argument: {other:?}"),
        })
        .collect();
    assert_eq!(
        owners,
        [(true, 0, "D".to_owned()), (true, 1, "E".to_owned())]
    );
}

/// An inner class that an import names, where the alias isn't inside the class
/// around it, has that class itself as the enclosing type.
#[test]
fn an_imported_inner_class_has_its_declaring_class_around_it() {
    let aliases = Aliases::new(&["package p\n\
        import p.Plain.Inner\n\
        import p.Plain.Inner as Renamed\n\
        class Plain { inner class Inner }\n\
        typealias Imported = Inner\n\
        typealias ByNewName = Renamed\n\
        typealias Qualified = Plain.Inner\n"]);
    let qualified = aliases.body("Qualified");
    for alias in ["Imported", "ByNewName"] {
        assert_eq!(aliases.text(alias), "p.Plain.Inner", "{alias}");
        assert_eq!(aliases.body(alias), qualified, "{alias}");
    }
}

/// An alias of another file resolves with the imports of that file.
#[test]
fn an_alias_resolves_where_it_is_declared() {
    let aliases = Aliases::new(&[
        "package q\nclass Same\n",
        "package r\nclass Same\n",
        "package lib\nimport q.Same\ntypealias Theirs = Same\ntypealias Both<T> = (T) -> Same\n",
        "package p\n\
         import lib.Both\n\
         import r.Same\n\
         typealias Ours = Same\n\
         typealias Through = lib.Theirs\n\
         typealias Mixed = Both<Same>\n",
    ]);
    assert_texts(
        &aliases,
        &[
            ("Ours", "r.Same"),
            ("Through", "q.Same"),
            ("Mixed", "(r.Same) -> q.Same"),
        ],
    );
}

/// A class that the alias names keeps the file that declares it.
#[test]
fn a_resolved_class_keeps_its_declaring_file() {
    let aliases = Aliases::new(&["package q\nclass A\n", "package p\ntypealias Used = q.A\n"]);
    let class = aliases.body("Used").class_id().expect("a class");
    let DeclOrigin::Source(file) = class.origin(aliases.db()) else {
        panic!("a source class: {:?}", class.origin(aliases.db()));
    };
    assert_ne!(file, aliases.file());
}

/// The database of a workspace, and the queries that it runs.
struct Watched {
    aliases: Aliases,
    runs: Arc<Mutex<Option<Vec<String>>>>,
}

impl Watched {
    fn new(files: &[&str]) -> Self {
        let runs = Arc::new(Mutex::new(Some(Vec::new())));
        let db = TestDb::with_logs(Arc::clone(&runs));
        Self {
            aliases: Aliases::in_db(db, files),
            runs,
        }
    }

    /// The type of `alias`, and how many aliases were expanded to read it.
    fn read(&self, alias: &str) -> (String, usize) {
        self.runs.lock().replace(Vec::new());
        let text = self.aliases.text(alias);
        let runs = self.runs.lock().take().unwrap_or_default();
        let expansions = runs
            .iter()
            .filter(|run| run.contains("source_alias_expansion("))
            .count();
        (text, expansions)
    }
}

/// An edit that leaves the declarations as they are expands no alias again, and
/// one that changes a right-hand side expands that alias and those that name it.
#[test]
fn only_an_edit_to_a_declaration_expands_an_alias_again() {
    let library = "package lib\nclass A\nclass B\ntypealias Base = A\nfun f() { println(1) }\n";
    let user = "package p\ntypealias Used = lib.Base\ntypealias Apart = Used?\n";
    let mut watched = Watched::new(&[library, user]);
    assert_eq!(watched.read("Apart"), ("lib.A?".to_owned(), 3));
    assert_eq!(watched.read("Apart"), ("lib.A?".to_owned(), 0), "unchanged");

    watched
        .aliases
        .edit(0, &library.replace("println(1)", "println(20)"));
    assert_eq!(watched.read("Apart"), ("lib.A?".to_owned(), 0), "a body");

    watched
        .aliases
        .edit(0, &library.replace("fun f()", "/* why */ fun f()"));
    assert_eq!(watched.read("Apart"), ("lib.A?".to_owned(), 0), "a comment");

    watched
        .aliases
        .edit(0, &library.replace("Base = A", "Base = B"));
    assert_eq!(
        watched.read("Apart"),
        ("lib.B?".to_owned(), 3),
        "a right-hand side"
    );
}

/// An edit to an import of the declaring file changes what its alias names.
#[test]
fn an_edit_to_an_import_changes_the_type() {
    let declaring = "package p\nimport q.Same\ntypealias Used = Same\n";
    let mut watched = Watched::new(&[
        "package q\nclass Same\n",
        "package r\nclass Same\n",
        declaring,
    ]);
    assert_eq!(watched.read("Used"), ("q.Same".to_owned(), 1));
    watched
        .aliases
        .edit(2, &declaring.replace("import q", "import r"));
    assert_eq!(watched.read("Used"), ("r.Same".to_owned(), 1));
}

/// An edit that makes two aliases name each other gives both no type, and one
/// that opens the cycle gives the types back.
#[test]
fn an_edit_that_closes_a_cycle_ends_the_expansion() {
    let open = "package p\nclass A\ntypealias First = Second\ntypealias Second = A\n";
    let mut watched = Watched::new(&[open]);
    assert_eq!(watched.read("First").0, "p.A");
    watched
        .aliases
        .edit(0, &open.replace("Second = A", "Second = First"));
    let body = watched.aliases.body("First");
    assert_eq!(body.error_kind(), Some(AliasError::Recursive));
    drop(body);
    watched.aliases.edit(0, open);
    assert_eq!(watched.read("First").0, "p.A", "an open chain again");
}
