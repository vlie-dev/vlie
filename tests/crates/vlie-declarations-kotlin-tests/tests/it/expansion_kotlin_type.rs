// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which written types are `kotlin.Unit` and `kotlin.Nothing`, and the classes
//! that a declaration is in. No library declares the two classes here.

use vlie_declaration_types::ItemLoc;
use vlie_declarations_kotlin::ExpandedType::{Nothing, Other, Unit};
use vlie_declarations_kotlin::{ExpandedType, expand_kotlin_type, item_loc_class_path};
use vlie_item_tree::{Name, TypeRef, WildcardBound, queries::item_tree};
use vlie_salsa::{FileId, TestDb};
use vlie_type_model::Nullability;

use crate::expansion_support::Aliases;

/// Checks what each written type of `rows` is in a file with `declarations`,
/// outside any class, beside the files `others`.
fn assert_kinds(others: &[&str], declarations: &str, rows: &[(&str, ExpandedType)]) {
    use std::fmt::Write as _;
    let mut source = format!("{declarations}\n");
    for (index, (ty, _)) in rows.iter().enumerate() {
        writeln!(source, "fun use{index}(): {ty} = TODO()").expect("a string");
    }
    let files: Vec<&str> = others.iter().copied().chain([source.as_str()]).collect();
    let aliases = Aliases::new(&files);
    for (index, (ty, expected)) in rows.iter().enumerate() {
        let written = aliases.result_of(&format!("use{index}"));
        let kind = expand_kotlin_type(aliases.db(), aliases.file(), &[], &written);
        assert_eq!(kind, *expected, "{ty}");
    }
}

/// The two builtins count under each name that reaches them, and only where the
/// type isn't nullable.
#[test]
fn a_builtin_counts_by_every_name_and_only_when_not_null() {
    assert_kinds(
        &[],
        "package p\n\
         annotation class Mark\n\
         class Box<T>\n\
         typealias Done = Unit\n\
         typealias Never = Nothing\n\
         typealias MaybeDone = Unit?\n\
         typealias Chain = Done\n\
         typealias Id<T> = Box<T>\n",
        &[
            ("Unit", Unit),
            ("kotlin.Unit", Unit),
            ("@Mark Unit", Unit),
            ("(Unit)", Unit),
            ("Done", Unit),
            ("Chain", Unit),
            ("Unit?", Other),
            ("Done?", Other),
            ("MaybeDone", Other),
            ("@Mark Unit?", Other),
            ("Nothing", Nothing),
            ("kotlin.Nothing", Nothing),
            ("Never", Nothing),
            ("Nothing?", Other),
            ("Never?", Other),
            ("Any", Other),
            ("Box<Unit>", Other),
            ("Id<Unit>", Other),
            ("() -> Unit", Other),
            ("Missing", Other),
            ("kotlin.Missing", Other),
            ("p.Unit", Other),
        ],
    );
}

/// An import that renames a builtin takes its own name away, as it does for any
/// other class. Its qualified name stays.
#[test]
fn a_renamed_builtin_counts_by_its_new_name_only() {
    assert_kinds(
        &[],
        "package p\nimport kotlin.Unit as U\nimport kotlin.Nothing\n",
        &[
            ("U", Unit),
            ("U?", Other),
            ("Unit", Other),
            ("kotlin.Unit", Unit),
            ("Nothing", Nothing),
        ],
    );
}

/// A class of the workspace with the name of a builtin is another class. An
/// explicit import and the file's own package come before the default import,
/// and a star import after it.
#[test]
fn a_class_with_the_name_of_a_builtin_is_another_class() {
    let others = [
        "package pa\nclass Unit\n",
        "package pb\nclass Unit\nclass Nothing\n",
    ];
    assert_kinds(
        &others,
        "package p\nimport pa.Unit\n",
        &[("Unit", Other), ("kotlin.Unit", Unit), ("Nothing", Nothing)],
    );
    assert_kinds(
        &others,
        "package p\nimport pa.*\nimport pb.*\n",
        &[("Unit", Unit), ("Nothing", Nothing), ("pa.Unit", Other)],
    );
    assert_kinds(
        &others,
        "package p\nimport pa.Unit\nimport pb.Unit\n",
        &[("Unit", Other), ("kotlin.Unit", Unit)],
    );
    assert_kinds(
        &others,
        "package pb\n",
        &[("Unit", Other), ("Nothing", Other), ("kotlin.Unit", Unit)],
    );
}

/// What `ty` is inside the class at `class_path` of `source`.
fn kind_in(source: &str, class_path: &[&str], ty: &TypeRef) -> ExpandedType {
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin(source);
    db.seal_workspace();
    let path: Vec<Name> = class_path.iter().copied().map(Name::new).collect();
    expand_kotlin_type(db.db(), file, &path, ty)
}

fn unit() -> TypeRef {
    TypeRef::named([], Name::new("Unit"))
}

/// The classes around a type hide the builtin with a parameter of theirs that
/// the type can see, and with a class of theirs.
#[test]
fn a_parameter_or_a_member_of_a_class_around_hides_the_builtin() {
    let nested = |modifier: &str| {
        format!("package p\nclass Outer<Unit> {{ {modifier} class In {{ class Last }} }}\n")
    };
    let member = "package p\nclass Outer { class Unit; class In }\nclass Apart\n";
    for (case, source, path, expected) in [
        ("its own class", nested("inner"), &["Outer"][..], Other),
        ("an inner class", nested("inner"), &["Outer", "In"], Other),
        ("a nested class", nested(""), &["Outer", "In"], Unit),
        (
            "a nested class of an inner one",
            nested("inner"),
            &["Outer", "In", "Last"],
            Unit,
        ),
        ("outside the class", nested("inner"), &[], Unit),
        ("a member class", member.to_owned(), &["Outer"], Other),
        (
            "a member of the class around",
            member.to_owned(),
            &["Outer", "In"],
            Other,
        ),
        ("another class", member.to_owned(), &["Apart"], Unit),
        (
            "a class that isn't declared",
            member.to_owned(),
            &["Gone"],
            Unit,
        ),
        (
            "a member that isn't declared",
            member.to_owned(),
            &["Outer", "Gone", "In"],
            Other,
        ),
    ] {
        assert_eq!(kind_in(&source, path, &unit()), expected, "{case}");
    }
}

/// An alias that a class declares is read through the classes around the type.
#[test]
fn a_member_alias_is_read_inside_its_class() {
    let source = "package p\nclass Outer { typealias Done = Unit\n typealias Any = Nothing }\n";
    let done = TypeRef::named([], Name::new("Done"));
    assert_eq!(kind_in(source, &["Outer"], &done), Unit);
    assert_eq!(kind_in(source, &[], &done), Other);
    let qualified = TypeRef::named([Name::new("Outer")], Name::new("Done"));
    assert_eq!(kind_in(source, &[], &qualified), Unit);
}

/// Only a named type, with its annotations and `& Any` taken off, can be one of
/// the two, and only in a file that exists.
#[test]
fn a_type_without_a_name_is_neither_builtin() {
    let boxed = || Box::new(unit());
    for (case, ty, expected) in [
        (
            "a definitely non-null type",
            TypeRef::DefinitelyNonNull(boxed()),
            Unit,
        ),
        (
            "an annotated definitely non-null type",
            TypeRef::Annotated {
                annotations: Box::default(),
                outward: 0,
                inner: Box::new(TypeRef::DefinitelyNonNull(boxed())),
            },
            Unit,
        ),
        (
            "an array",
            TypeRef::Array {
                element: boxed(),
                nullable: Nullability::NotNull,
            },
            Other,
        ),
        (
            "a projection",
            TypeRef::Wildcard {
                bound: Some((WildcardBound::Extends, boxed())),
            },
            Other,
        ),
        ("an unknown type", TypeRef::Error, Other),
    ] {
        assert_eq!(kind_in("package p\n", &[], &ty), expected, "{case}");
    }
    let db = TestDb::new();
    let kind = expand_kotlin_type(db.db(), FileId::new(7), &[], &unit());
    assert_eq!(kind, Other, "a file that doesn't exist");
}

/// The path of a declaration has the name of each class that the location goes
/// through, and ends before a member that is no class.
#[test]
fn a_location_goes_through_the_classes_around_it() {
    let mut db = TestDb::new();
    let (source, _) = db.add_kotlin(
        "fun top() {}\n\
         class Outer {\n\
             fun member() {}\n\
             class In { val last = 1 }\n\
         }\n",
    );
    db.seal_workspace();
    let path = |loc: ItemLoc| -> Vec<String> {
        item_loc_class_path(item_tree(db.db(), source), &loc)
            .iter()
            .map(ToString::to_string)
            .collect()
    };
    let top = |index| ItemLoc::top_level(index);
    for (case, loc, expected) in [
        ("a function", top(0), &[][..]),
        ("a class", top(1), &["Outer"]),
        ("no declaration", top(2), &[]),
        ("a member function", top(1).nested(0), &["Outer"]),
        ("a nested class", top(1).nested(1), &["Outer", "In"]),
        ("its property", top(1).nested(1).nested(0), &["Outer", "In"]),
        ("no member", top(1).nested(9), &["Outer"]),
        ("below no member", top(1).nested(0).nested(1), &["Outer"]),
    ] {
        assert_eq!(path(loc), expected, "{case}");
    }
    let (empty, _) = db.add_kotlin("");
    let none = item_loc_class_path(item_tree(db.db(), empty), &top(0));
    assert_eq!(none, Vec::<Name>::new(), "an empty file");
}
