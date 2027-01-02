// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type of a library's typealias, read from the Kotlin metadata of class
//! files that each test builds.

use vlie_binary_declarations::kotlin_model::{KotlinType, KotlinTypeProjection, KotlinVariance};
use vlie_declaration_types::{TypeAliasLoc, kotlin_metadata_type_ref};
use vlie_declarations_kotlin::{
    AliasError, ExpandedAliasType, ExpandedTypeArg, MAX_ALIAS_EXPANSION_DEPTH,
    MAX_ALIAS_EXPANSION_NODES, expanded_alias_decl,
};
use vlie_item_tree::Name;
use vlie_salsa::DeclOrigin;

use crate::expansion_metadata::{Alias, Library, Ty, alias, class, function, param, param_named};
use crate::expansion_support::{Aliases, written};

/// Classes that the metadata of the tests names.
const CLASSES: &str = "package p\n\
    class A\n\
    class B\n\
    class Box<T>\n\
    class Pair<T, U>\n\
    class Outer<T> { inner class Inner<U>; class Nested }\n";

const USER: &str = "package user\n";

fn library(aliases: &[Alias]) -> Aliases {
    Aliases::with_library(
        &Library::new().facade("lib/AliasesKt", aliases),
        &[CLASSES, USER],
    )
}

/// Checks that each metadata type of `rows`, as the type of an alias with the
/// parameters `X` and `Y`, reads as the type beside it.
fn assert_lowered(rows: &[(Ty, &str)]) {
    let declared: Vec<Alias> = rows
        .iter()
        .enumerate()
        .map(|(index, (ty, _))| {
            Alias::new(&format!("Use{index}"), &[(0, "X"), (1, "Y")], ty.clone())
        })
        .collect();
    let aliases = library(&declared);
    for (index, (_, expected)) in rows.iter().enumerate() {
        let text = aliases.text(&format!("lib.Use{index}"));
        assert_eq!(text, *expected, "row {index}");
    }
}

#[test]
fn a_class_keeps_its_arguments_and_its_nullability() {
    let a = || class("p/A");
    assert_lowered(&[
        (a(), "p.A"),
        (a().nullable(), "p.A?"),
        (a().flexible(), "p.A!"),
        (class("p/Box").arg(a()), "p.Box<p.A>"),
        (class("p/Box").arg(a().nullable()), "p.Box<p.A?>"),
        (class("p/Box").arg_out(a()), "p.Box<out p.A>"),
        (class("p/Box").arg_in(a()), "p.Box<in p.A>"),
        (class("p/Box").star(), "p.Box<*>"),
        (
            class("p/Pair").arg(a()).arg_out(class("p/Box").star()),
            "p.Pair<p.A, out p.Box<*>>",
        ),
        (class("p/Outer.Nested"), "p.Outer.Nested"),
        (
            class("p/Outer.Inner")
                .arg(a())
                .outer(class("p/Outer").arg(param(0)))
                .nullable(),
            "p.Outer<X>.Inner<p.A>?",
        ),
        (class("kotlin/Any").nullable(), "kotlin.Any?"),
    ]);
}

/// Metadata names a type parameter by its id, or by its name where the table of
/// the declaration doesn't have to hold an id.
#[test]
fn a_type_parameter_reads_by_its_id_or_its_name() {
    assert_lowered(&[
        (param(0), "X"),
        (param(1), "Y"),
        (param(1).nullable(), "Y?"),
        (param(0).non_null(), "(X & Any)"),
        (param_named("Y"), "Y"),
        (param_named("Y").nullable(), "Y?"),
        (param(7), "<error>"),
        (param_named("Z"), "<error>"),
        (class("p/Box").arg(param(7)), "p.Box<<error>>"),
        (Ty::default(), "<error>"),
        (class("p/Box").arg(Ty::default()), "p.Box<<error>>"),
    ]);
    // The id says which parameter it is, and not its position.
    let aliases = library(&[Alias::new(
        "Use",
        &[(7, "X"), (3, "Y")],
        class("p/Pair").arg(param(3)).arg(param(7)),
    )]);
    let declaration = aliases.declaration("lib.Use");
    assert_eq!(&*declaration.type_params, [Name::new("X"), Name::new("Y")]);
    let ExpandedAliasType::Class { args, .. } = declaration.body.as_ref() else {
        panic!("a class: {:?}", declaration.body);
    };
    let positions: Vec<u16> = args
        .iter()
        .map(|arg| match arg {
            ExpandedTypeArg::Invariant(ty) => match ty.as_ref() {
                ExpandedAliasType::AliasParam { index, .. } => *index,
                other => panic!("a parameter: {other:?}"),
            },
            other => panic!("an invariant argument: {other:?}"),
        })
        .collect();
    assert_eq!(positions, [1, 0]);
}

/// The metadata writes a function type as its function class, with annotations
/// that say which arguments are context parameters and a receiver.
#[test]
fn a_function_class_reads_as_a_function_type() {
    let (a, b) = (|| class("p/A"), || class("p/B"));
    let continuation = |result: Ty| class("kotlin/coroutines/Continuation").arg(result);
    let any = || class("kotlin/Any").nullable();
    assert_lowered(&[
        (function(&[a()]), "() -> p.A"),
        (function(&[a(), b()]), "(p.A) -> p.B"),
        (function(&[a(), b()]).extension(), "p.A.() -> p.B"),
        (function(&[a(), b()]).context(1), "context(p.A) () -> p.B"),
        (
            function(&[a(), b(), a(), b()]).context(1).extension(),
            "context(p.A) p.B.(p.A) -> p.B",
        ),
        (function(&[a(), b()]).nullable(), "((p.A) -> p.B)?"),
        (function(&[a(), b()]).flexible(), "((p.A) -> p.B)!"),
        (function(&[a().nullable(), param(0)]), "(p.A?) -> X"),
        // More context parameters than there are arguments before the result.
        (function(&[a(), b()]).context(5), "context(p.A) () -> p.B"),
        // A `suspend` function is written as the function it compiles to.
        (
            function(&[a(), continuation(b()), any()]).suspend(),
            "suspend (p.A) -> p.B",
        ),
        (
            function(&[a(), continuation(b()), any()]),
            "(p.A, kotlin.coroutines.Continuation<p.B>) -> kotlin.Any?",
        ),
        (
            class("kotlin/coroutines/SuspendFunction1")
                .arg(a())
                .arg(b()),
            "suspend (p.A) -> p.B",
        ),
        // A function class with other arguments than it declares is a class.
        (
            class("kotlin/Function2").arg(a()).arg(b()),
            "kotlin.Function2<p.A, p.B>",
        ),
        (class("kotlin/Function").arg(a()), "kotlin.Function<p.A>"),
    ]);
}

/// A projection in a function type reads as it does in a source alias: nothing
/// can be passed for a starred parameter, and a starred result can be anything.
#[test]
fn a_projected_function_argument_reads_as_a_part_of_the_type() {
    let (a, b) = (|| class("p/A"), || class("p/B"));
    let one = || class("kotlin/Function1");
    let continuation = class("kotlin/coroutines/Continuation").star();
    assert_lowered(&[
        (one().star().arg(b()), "(kotlin.Nothing) -> p.B"),
        (one().arg(a()).star(), "(p.A) -> kotlin.Any?"),
        (one().star().star(), "(kotlin.Nothing) -> kotlin.Any?"),
        (one().arg_in(a()).arg_out(b()), "(p.A) -> p.B"),
        (
            one().star().arg(b()).extension(),
            "kotlin.Nothing.() -> p.B",
        ),
        (
            one().star().arg(b()).context(1),
            "context(kotlin.Nothing) () -> p.B",
        ),
        (
            function(&[continuation, class("kotlin/Any").nullable()]).suspend(),
            "suspend () -> kotlin.Any?",
        ),
    ]);
}

/// The type of any other library declaration, which keeps its names unresolved,
/// reads a starred function argument in the same way.
#[test]
fn a_starred_function_argument_of_a_declaration_is_no_projection() {
    let projected = |variance, name: &str| KotlinTypeProjection::Type {
        variance,
        ty: KotlinType::class(name),
    };
    let result = || projected(KotlinVariance::Invariant, "p.B");
    for (arguments, expected) in [
        (
            [KotlinTypeProjection::Star, result()],
            "(kotlin.Nothing) -> p.B",
        ),
        (
            [result(), KotlinTypeProjection::Star],
            "(p.B) -> kotlin.Any?",
        ),
        (
            [
                projected(KotlinVariance::In, "p.A"),
                projected(KotlinVariance::Out, "p.B"),
            ],
            "(p.A) -> p.B",
        ),
    ] {
        let function = KotlinType {
            arguments: arguments.to_vec(),
            ..KotlinType::class("kotlin.Function1")
        };
        assert_eq!(written(&kotlin_metadata_type_ref(&function)), expected);
    }
}

/// A class that no source and no library declares keeps the name that the
/// metadata gives it, with its package and its nesting.
#[test]
fn a_class_that_is_not_declared_keeps_its_name() {
    let aliases = library(&[
        Alias::new("Gone", &[], class("gone/deep/Missing.Inner")),
        Alias::new("GoneMember", &[], class("p/Outer.Missing")),
        Alias::new("GoneRoot", &[], class("Missing")),
        Alias::new("Dollars", &[], class("gone/Missing$1.Sub$2")),
        Alias::new("Package", &[], class("p/Outer/Nested")),
    ]);
    for (alias, package, path) in [
        ("lib.Gone", "gone.deep", &["Missing", "Inner"][..]),
        ("lib.GoneMember", "p", &["Outer", "Missing"]),
        ("lib.GoneRoot", "", &["Missing"]),
        ("lib.Dollars", "gone", &["Missing$1", "Sub$2"]),
        // A package is no class, also where a class has its name.
        ("lib.Package", "p.Outer", &["Nested"]),
    ] {
        let class = aliases.body(alias).class_id().expect("a class");
        let name = class.fqn(aliases.db());
        assert_eq!(name.package, package, "{alias}");
        let classes: Vec<&str> = name.class_path.iter().map(|name| name.as_str()).collect();
        assert_eq!(classes, path, "{alias}");
        assert_eq!(class.origin(aliases.db()), DeclOrigin::Bytecode, "{alias}");
    }
}

/// An alias that the metadata names is expanded with the arguments of the use.
#[test]
fn an_alias_in_metadata_expands_with_its_arguments() {
    let a = || class("p/A");
    let target = Alias::new(
        "Target",
        &[(0, "T"), (1, "U")],
        class("p/Pair").arg(param(1)).arg_out(param(0)),
    );
    let uses = [
        (
            alias("lib/Target").arg(a()).arg(param(5)),
            "p.Pair<X, out p.A>",
        ),
        (alias("lib/Target").arg(a()).star(), "p.Pair<*, out p.A>"),
        (alias("lib/Target").arg(a()), "p.Pair<<error>, out p.A>"),
        (
            alias("lib/Target").arg(a()).arg_in(a()).nullable(),
            "p.Pair<in p.A, out p.A>?",
        ),
        (
            class("p/Box").arg(alias("lib/Target").arg(a()).arg(a())),
            "p.Box<p.Pair<p.A, out p.A>>",
        ),
        (alias("lib/Holder.Member").arg(a()), "p.Box<p.A>"),
        (alias("lib/Missing"), "<error>"),
        (alias("lib/Holder.Missing"), "<error>"),
        (alias("lib/Gone.Member"), "<error>"),
        (alias("gone/Target"), "<error>"),
    ];
    let mut declared = vec![target];
    for (index, (ty, _)) in uses.iter().enumerate() {
        declared.push(Alias::new(&format!("Use{index}"), &[(5, "X")], ty.clone()));
    }
    let library = Library::new().facade("lib/AliasesKt", &declared).class(
        "lib/Holder",
        false,
        &[],
        &[Alias::new(
            "Member",
            &[(0, "T")],
            class("p/Box").arg(param(0)),
        )],
    );
    let aliases = Aliases::with_library(&library, &[CLASSES, USER]);
    for (index, (_, expected)) in uses.iter().enumerate() {
        let text = aliases.text(&format!("lib.Use{index}"));
        assert_eq!(text, *expected, "row {index}");
    }
}

/// Source in the workspace comes before a library that declares the same alias,
/// and an exceeded bound in it ends the type that names it.
#[test]
fn an_alias_in_metadata_reads_a_workspace_alias_first() {
    let too_many = vec!["Any"; MAX_ALIAS_EXPANSION_NODES].join(", ");
    let source = format!(
        "package lib\n\
         class Own<T>\n\
         typealias Target = Own<Any>\n\
         typealias Over = Own<{too_many}>\n\
         typealias Lost = NotDeclared\n"
    );
    let aliases = Aliases::with_library(
        &Library::new().facade(
            "lib/AliasesKt",
            &[
                Alias::new("Target", &[], class("p/A")),
                Alias::new("Use", &[], class("p/Box").arg(alias("lib/Target"))),
                Alias::new("UseOver", &[], class("p/Box").arg(alias("lib/Over"))),
                Alias::new("UseLost", &[], class("p/Box").arg(alias("lib/Lost"))),
            ],
        ),
        &[CLASSES, &source, USER],
    );
    assert_eq!(aliases.text("lib.Use"), "p.Box<lib.Own<kotlin.Any>>");
    assert_eq!(aliases.text("lib.UseLost"), "p.Box<<error>>");
    assert_eq!(
        aliases.body("lib.UseOver").error_kind(),
        Some(AliasError::LimitExceeded)
    );
}

/// Metadata that names an alias in its own type stands for no type there, and an
/// alias that is named twice beside itself is on no cycle.
#[test]
fn a_cycle_in_metadata_is_an_error_where_it_closes() {
    let aliases = library(&[
        Alias::new("Self", &[], alias("lib/Self")),
        Alias::new("First", &[], alias("lib/Second")),
        Alias::new("Second", &[], class("p/Box").arg(alias("lib/First"))),
        Alias::new("Leaf", &[], class("p/A")),
        Alias::new(
            "Twice",
            &[],
            class("p/Pair")
                .arg(alias("lib/Leaf"))
                .arg(alias("lib/Leaf")),
        ),
    ]);
    assert_eq!(
        aliases.body("lib.Self").error_kind(),
        Some(AliasError::Recursive)
    );
    assert_eq!(aliases.text("lib.First"), "p.Box<<error>>");
    assert_eq!(aliases.text("lib.Twice"), "p.Pair<p.A, p.A>");
}

/// The bounds of a source alias hold for the metadata of a library too.
#[test]
fn metadata_holds_at_most_the_node_and_depth_limits() {
    let wide = |args: usize| (0..args).fold(class("p/Box"), |ty, _| ty.arg(class("p/A")));
    let chain_end = MAX_ALIAS_EXPANSION_DEPTH + 1;
    let mut declared = vec![
        Alias::new("Widest", &[], wide(MAX_ALIAS_EXPANSION_NODES - 1)),
        Alias::new("TooWide", &[], wide(MAX_ALIAS_EXPANSION_NODES)),
        Alias::new(
            "StarsTakeNoNode",
            &[],
            (0..MAX_ALIAS_EXPANSION_NODES).fold(class("p/Box"), |ty, _| ty.star()),
        ),
        Alias::new(
            "TooWideInside",
            &[],
            class("p/Box").arg(wide(MAX_ALIAS_EXPANSION_NODES - 1)),
        ),
        Alias::new(
            "TooWideForNonNull",
            &[],
            wide(MAX_ALIAS_EXPANSION_NODES - 1).non_null(),
        ),
        Alias::new("Chain0", &[], class("p/A")),
    ];
    for step in 1..=chain_end {
        let previous = format!("lib/Chain{}", step - 1);
        declared.push(Alias::new(&format!("Chain{step}"), &[], alias(&previous)));
    }
    let aliases = library(&declared);
    let over = Some(AliasError::LimitExceeded);
    for (alias, expected) in [
        ("lib.Widest".to_owned(), None),
        ("lib.TooWide".to_owned(), over),
        ("lib.StarsTakeNoNode".to_owned(), None),
        ("lib.TooWideInside".to_owned(), over),
        ("lib.TooWideForNonNull".to_owned(), over),
        (format!("lib.Chain{}", chain_end - 1), None),
        (format!("lib.Chain{chain_end}"), over),
    ] {
        assert_eq!(aliases.body(&alias).error_kind(), expected, "{alias}");
    }
}

/// An alias inside a class reads the parameters of that class, and of the ones
/// around it as far as each class is an inner one.
#[test]
fn a_member_alias_reads_the_parameters_that_its_class_sees() {
    let boxed = |id| class("p/Box").arg(param(id));
    let library = Library::new()
        .facade("lib/AliasesKt", &[])
        .class(
            "lib/Out",
            false,
            &[(0, "O")],
            &[
                Alias::new("Own", &[], boxed(0)),
                Alias::new("Hidden", &[(1, "O")], class("p/Box").arg(param_named("O"))),
            ],
        )
        .class(
            "lib/Out.In",
            true,
            &[(1, "I"), (2, "J")],
            &[
                Alias::new("Near", &[], boxed(2)),
                Alias::new("Far", &[], boxed(0)),
                // The table of this class has no id for a name of the other.
                Alias::new("ByName", &[], class("p/Box").arg(param_named("O"))),
                Alias::new("None", &[], boxed(9)),
            ],
        )
        .class(
            "lib/Out.Flat",
            false,
            &[(1, "F")],
            &[
                Alias::new("Near", &[], boxed(1)),
                Alias::new("Far", &[], boxed(0)),
            ],
        );
    let aliases = Aliases::with_library(&library, &[CLASSES, USER]);
    // The owner, the position and the name of the parameter of each alias.
    for (alias, expected) in [
        ("lib.Out.Own", Some(("lib.Out", 0, "O"))),
        ("lib.Out.In.Near", Some(("lib.Out.In", 1, "J"))),
        ("lib.Out.In.Far", Some(("lib.Out", 0, "O"))),
        ("lib.Out.In.ByName", Some(("lib.Out", 0, "O"))),
        ("lib.Out.In.None", None),
        ("lib.Out.Flat.Near", Some(("lib.Out.Flat", 0, "F"))),
        ("lib.Out.Flat.Far", None),
    ] {
        let body = aliases.body(alias);
        let ExpandedAliasType::Class { args, .. } = body.as_ref() else {
            panic!("{alias}: {body:?}");
        };
        let [ExpandedTypeArg::Invariant(argument)] = &args[..] else {
            panic!("{alias}: {args:?}");
        };
        let found = match argument.as_ref() {
            ExpandedAliasType::EnclosingTypeParam {
                owner, index, name, ..
            } => {
                let class = owner.fqn(aliases.db());
                let owner = format!("{}.{}", class.package, class.class_path.join("."));
                Some((owner, *index, name.to_string()))
            }
            ExpandedAliasType::Error(AliasError::Unresolved) => None,
            other => panic!("{alias}: {other:?}"),
        };
        let expected = expected.map(|(owner, index, name): (&str, u16, &str)| {
            (owner.to_owned(), index, name.to_owned())
        });
        assert_eq!(found, expected, "{alias}");
    }
    let hidden = aliases.body("lib.Out.Hidden");
    let ExpandedAliasType::Class { args, .. } = hidden.as_ref() else {
        panic!("a class: {hidden:?}");
    };
    assert!(
        matches!(
            &args[..],
            [ExpandedTypeArg::Invariant(ty)]
                if matches!(ty.as_ref(), ExpandedAliasType::AliasParam { index: 0, .. })
        ),
        "the parameter of the alias hides that of the class: {args:?}"
    );
}

/// A class around the alias whose metadata can't be read still has the names of
/// its parameters in its generic signature.
#[test]
fn a_member_alias_reads_a_parameter_from_the_signature_of_a_class() {
    let boxed = |name| class("p/Box").arg(param_named(name));
    let library = Library::new()
        .facade("lib/AliasesKt", &[])
        .unreadable_class(
            "lib/Out",
            "<N:Ljava/lang/Object;O:Ljava/lang/Object;>Ljava/lang/Object;",
        )
        .class(
            "lib/Out.In",
            true,
            &[(0, "I")],
            &[
                Alias::new("Far", &[], boxed("O")),
                Alias::new("Gone", &[], boxed("Z")),
            ],
        );
    let aliases = Aliases::with_library(&library, &[CLASSES, USER]);
    assert_eq!(aliases.text("lib.Out.In.Far"), "p.Box<O>");
    assert_eq!(aliases.text("lib.Out.In.Gone"), "p.Box<<error>>");
}

/// kotlinc writes both forms of the type. An alias with only the written one
/// stands for it, and one with neither stands for nothing.
#[test]
fn an_alias_without_an_expanded_type_reads_the_written_one() {
    let aliases = library(&[
        Alias::unexpanded("Written", Some(class("p/Box").arg(class("p/A")))),
        Alias::unexpanded("Neither", None),
        Alias::new("UseNeither", &[], class("p/Box").arg(alias("lib/Neither"))),
    ]);
    assert_eq!(aliases.text("lib.Written"), "p.Box<p.A>");
    assert_eq!(
        aliases.body("lib.Neither").error_kind(),
        Some(AliasError::Unresolved)
    );
    assert_eq!(aliases.text("lib.UseNeither"), "p.Box<<error>>");
}

/// A location that holds no alias has no declaration.
#[test]
fn a_location_without_an_alias_has_no_declaration() {
    let aliases = library(&[Alias::new("Only", &[], class("p/A"))]);
    let TypeAliasLoc::Library { facade, index } = aliases.alias("lib.Only") else {
        panic!("a library alias");
    };
    assert_eq!(index, 0);
    let next = TypeAliasLoc::Library { facade, index: 1 };
    assert_eq!(
        expanded_alias_decl(aliases.db(), aliases.file(), next),
        None
    );
}
