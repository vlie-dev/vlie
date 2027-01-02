// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The DSL markers a receiver's class carries, and which implicit receivers a
//! marker they share hides (REQ-2526).

use std::sync::Arc;

use crate::common::{ClassFile, Recorded, body_of, class, jar_of, local, receivers_shown, ty};
use vlie_declaration_resolution::file_import_map;
use vlie_declaration_resolution::receivers::{
    compute_static_receivers, dsl_markers_of, receivers_in_force,
};
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};

/// A stand-in for the standard library's annotation.
const STDLIB: &str = "package kotlin\nannotation class DslMarker";

/// The names of the markers of `of`, as `from` reads them.
fn markers(db: &dyn Db, from: SourceFile, of: TypeId<'_>) -> String {
    dsl_markers_of(db, from, of)
        .iter()
        .map(|marker| marker.fqn(db).display())
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn a_class_carries_the_markers_on_it_and_on_its_supertypes() {
    let mut db = TestDb::new();
    db.add_kotlin(STDLIB);
    let (file, _) = db.add_kotlin(
        "package p
         @DslMarker annotation class Html
         @DslMarker annotation class Form
         annotation class Plain
         class None
         @Plain class Unmarked
         @Html class Direct
         @Html @Plain @Form class Both
         @Html open class Base
         @Form interface Face
         class Sub : Base()
         class Implements : Face
         class Diamond : Face, Base()
         @Html class Twice : Base()
         typealias AsBase = Base
         class ThroughAlias : AsBase()
         class Broken : Missing(), Face",
    );
    db.seal_workspace();
    let db = db.db();
    for (name, expected) in [
        ("None", ""),
        ("Unmarked", ""),
        ("Html", ""),
        ("Direct", "p.Html"),
        ("Both", "p.Html p.Form"),
        ("Sub", "p.Html"),
        ("Implements", "p.Form"),
        ("Diamond", "p.Html p.Form"),
        ("Twice", "p.Html"),
        ("ThroughAlias", "p.Html"),
        ("Broken", "p.Form"),
    ] {
        assert_eq!(markers(db, file, ty(db, "p", name)), expected, "{name}");
    }
}

#[test]
fn a_marker_is_what_the_name_on_the_annotation_class_resolves_to() {
    for (source, expected) in [
        ("@DslMarker annotation class M", "p.M"),
        ("@kotlin.DslMarker annotation class M", "p.M"),
        (
            "typealias Mark = DslMarker\n@Mark annotation class M",
            "p.M",
        ),
        ("annotation class M", ""),
        // Another annotation of the name isn't kotlin's.
        (
            "annotation class DslMarker\n@DslMarker annotation class M",
            "",
        ),
        ("@q.DslMarker annotation class M", ""),
        (
            "class Holder { annotation class DslMarker }\n@Holder.DslMarker annotation class M",
            "",
        ),
        // The marker isn't read through the annotation class's own markers.
        ("@DslMarker annotation class N\n@N annotation class M", ""),
    ] {
        let mut db = TestDb::new();
        db.add_kotlin(STDLIB);
        db.add_kotlin("package q\nannotation class DslMarker");
        let (file, _) = db.add_kotlin(&format!("package p\n{source}\n@M class C"));
        db.seal_workspace();
        let db = db.db();
        assert_eq!(markers(db, file, ty(db, "p", "C")), expected, "{source}");
    }
}

#[test]
fn a_marker_is_known_by_name_where_no_library_declares_it() {
    for (marker, expected) in [
        ("DslMarker", "p.M"),
        ("kotlin.DslMarker", "p.M"),
        ("other.DslMarker", ""),
        ("kotlin.other.DslMarker", ""),
        ("Dslmarker", ""),
    ] {
        let (mut db, file) = TestDb::single_kotlin(&format!(
            "package p\n@{marker} annotation class M\n@M class C"
        ));
        db.seal_workspace();
        let db = db.db();
        assert_eq!(markers(db, file, ty(db, "p", "C")), expected, "@{marker}");
    }
}

#[test]
fn an_annotation_resolves_where_the_class_it_is_on_is_declared() {
    let mut db = TestDb::new();
    db.add_kotlin(STDLIB);
    db.add_kotlin("package p\n@DslMarker annotation class M");
    db.add_kotlin("package q\nimport p.M as Renamed\n@Renamed class C\n@M class Unresolved");
    let (host, _) = db.add_kotlin(
        "package h
         class Host {
           @DslMarker annotation class In
           @In class Member
           @Host.In class Qualified
           @In class Other { @DslMarker annotation class In\n @In class Deep }
         }
         @In class Outside",
    );
    db.seal_workspace();
    let db = db.db();
    for (path, expected) in [
        // `host` imports neither name.
        ("q.C", "p.M"),
        ("q.Unresolved", ""),
        ("h.Host.Member", "h.Host.In"),
        ("h.Host.Qualified", "h.Host.In"),
        ("h.Host.Other", "h.Host.In"),
        ("h.Host.Other.Deep", "h.Host.Other.In"),
        ("h.Outside", ""),
    ] {
        assert_eq!(markers(db, host, class(db, path)), expected, "{path}");
    }
}

#[test]
fn a_class_declared_in_a_body_carries_its_markers() {
    let mut db = TestDb::new();
    db.add_kotlin(STDLIB);
    let (file, _) = db.add_kotlin(
        "package p
         @DslMarker annotation class Html
         @Html open class Base
         class Host {
           @DslMarker annotation class In
           fun f() {
             @Html class Direct
             @In class Member
             class Inherits : Base()
             @Html open class Local
             class OfLocal : Local()
             class Bare
           }
         }",
    );
    db.seal_workspace();
    let db = db.db();
    for (name, expected) in [
        ("Direct", "p.Html"),
        ("Member", "p.Host.In"),
        ("Inherits", "p.Html"),
        ("OfLocal", "p.Html"),
        ("Bare", ""),
    ] {
        assert_eq!(markers(db, file, local(db, file, name)), expected, "{name}");
    }
}

/// The receivers in force at the start of the body of `name`.
fn in_force(db: &dyn Db, file: SourceFile, name: &str) -> String {
    let func = body_of(db, file, name);
    let receivers = compute_static_receivers(db, &file_import_map(db, file), func);
    let body = vlie_hir_queries::function_body(db, func);
    receivers_shown(
        db,
        receivers_in_force(db, file.file_id(db), &body, body.scopes.root, &receivers),
    )
}

#[test]
fn a_shared_marker_hides_the_receiver_further_out() {
    // Each row agrees with kotlinc's DSL_SCOPE_VIOLATION on a call through
    // the receiver left out.
    for (declaration, expected) in [
        (
            "class Host { fun Plain.f() {} }",
            "ext p.Plain, this p.Host",
        ),
        (
            "@Html class Host { fun Plain.f() {} }",
            "ext p.Plain, this p.Host",
        ),
        ("class Host { fun A.f() {} }", "ext p.A, this p.Host"),
        ("@Html class Host { fun A.f() {} }", "ext p.A"),
        ("@Form class Host { fun A.f() {} }", "ext p.A, this p.Host"),
        ("@Form @Html class Host { fun A.f() {} }", "ext p.A"),
        ("@Html class Host { fun SubA.f() {} }", "ext p.SubA"),
        ("class Host : A() { fun B.f() {} }", "ext p.B"),
        ("@Html class Host { fun f() {} }", "this p.Host"),
        // The bounds of a type parameter are one receiver, whose markers
        // don't hide it from itself.
        ("fun <T> T.f() where T : A, T : B {}", "ext p.A, ext p.B"),
        (
            "class Host { fun <T> T.f() where T : A, T : B {} }",
            "ext p.A, ext p.B, this p.Host",
        ),
        (
            "@Html class Host { fun <T> T.f() where T : A, T : B {} }",
            "ext p.A, ext p.B",
        ),
        (
            "@Html class Host { fun <T> T.f() where T : Plain, T : B {} }",
            "ext p.Plain, ext p.B",
        ),
    ] {
        let mut db = TestDb::new();
        db.add_kotlin(STDLIB);
        db.add_kotlin(
            "package p
             @DslMarker annotation class Html
             @DslMarker annotation class Form
             @Html open class A
             @Html interface B
             class SubA : A()
             open class Plain",
        );
        let (file, _) = db.add_kotlin(&format!("package p\n{declaration}"));
        db.seal_workspace();
        assert_eq!(in_force(db.db(), file, "f"), expected, "{declaration}");
    }
}

#[test]
fn an_edit_of_a_body_reuses_the_markers_and_an_edit_of_an_annotation_does_not() {
    let source = |annotation: &str, body: &str| {
        format!("package p\n{annotation} class C {{ fun f() {{ {body} }} }}")
    };
    let mut recorded = Recorded::new();
    let db = &mut recorded.db;
    db.add_kotlin(STDLIB);
    db.add_kotlin("package p\n@DslMarker annotation class Html\nannotation class Other");
    let (file, _) = db.add_kotlin(&source("@Html", ""));
    let (reader, _) = db.add_kotlin("package q");
    db.seal_workspace();
    let ask = |recorded: &Recorded| {
        let db = recorded.db.db();
        let found = markers(db, reader, ty(db, "p", "C"));
        (found, recorded.runs_of("dsl_markers_of"))
    };
    assert_eq!(ask(&recorded), ("p.Html".to_owned(), 1), "the first read");
    recorded
        .db
        .set_file_text(file, &source("@Html", "val x = 1"));
    assert_eq!(ask(&recorded), ("p.Html".to_owned(), 0), "a body edit");
    recorded
        .db
        .set_file_text(file, &source("@Other", "val x = 1"));
    assert_eq!(ask(&recorded), (String::new(), 1), "an annotation edit");
}

/// The database of a library of `classes` and the Kotlin file `p.Reader`.
fn library(classes: &[ClassFile<'_>]) -> (tempfile::TempDir, TestDb, SourceFile) {
    let dir = tempfile::tempdir().expect("a directory for the archive");
    let mut db = TestDb::new();
    let jar = jar_of(&dir.path().join("lib.jar"), classes);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([jar]));
    db.db_mut().set_classpath(classpath);
    let (file, _) = db.add_kotlin("package p\nclass Reader");
    db.seal_workspace();
    (dir, db, file)
}

#[test]
fn a_class_file_carries_the_markers_it_names_by_binary_name() {
    let marker = |name| ClassFile {
        annotations: &["kotlin/DslMarker"],
        ..ClassFile::annotation(name)
    };
    let (_dir, db, file) = library(&[
        ClassFile::annotation("kotlin/DslMarker"),
        marker("lib/Top"),
        ClassFile::annotation("lib/Plain"),
        ClassFile::class("lib/Outer"),
        ClassFile {
            outer: Some(("lib/Outer", "In")),
            ..marker("lib/Outer$In")
        },
        ClassFile {
            outer: Some(("lib/Outer$In", "Deep")),
            ..marker("lib/Outer$In$Deep")
        },
        // A member class whose source name has a dollar sign.
        ClassFile {
            outer: Some(("lib/Outer", "A$B")),
            ..marker("lib/Outer$A$B")
        },
        // A dollar sign in the source name, which starts no member class.
        marker("lib/My$Mark"),
        marker("lib/$Lead"),
        marker("Unpackaged"),
        ClassFile {
            annotations: &["lib/Top"],
            ..ClassFile::class("lib/OnTop")
        },
        ClassFile {
            annotations: &["lib/Outer$In"],
            ..ClassFile::class("lib/OnIn")
        },
        ClassFile {
            annotations: &["lib/Outer$In$Deep"],
            ..ClassFile::class("lib/OnDeep")
        },
        ClassFile {
            annotations: &["lib/Outer$A$B"],
            ..ClassFile::class("lib/OnMemberDollar")
        },
        ClassFile {
            annotations: &["lib/My$Mark"],
            ..ClassFile::class("lib/OnDollar")
        },
        ClassFile {
            annotations: &["lib/$Lead"],
            ..ClassFile::class("lib/OnLead")
        },
        ClassFile {
            annotations: &["Unpackaged"],
            ..ClassFile::class("lib/OnUnpackaged")
        },
        ClassFile {
            annotations: &["lib/Plain", "lib/Missing", "lib/Outer$Missing", "lib/Top"],
            ..ClassFile::class("lib/OnSeveral")
        },
        ClassFile {
            annotations: &["lib/Plain"],
            ..ClassFile::class("lib/OnPlain")
        },
        ClassFile {
            superclass: "lib/OnTop",
            ..ClassFile::class("lib/Inherits")
        },
        ClassFile::class("lib/Bare"),
    ]);
    let db = db.db();
    for (name, expected) in [
        ("OnTop", "lib.Top"),
        ("OnIn", "lib.Outer.In"),
        ("OnDeep", "lib.Outer.In.Deep"),
        ("OnMemberDollar", "lib.Outer.A$B"),
        ("OnDollar", "lib.My$Mark"),
        ("OnLead", "lib.$Lead"),
        ("OnUnpackaged", "Unpackaged"),
        ("OnSeveral", "lib.Top"),
        ("OnPlain", ""),
        ("Inherits", "lib.Top"),
        ("Bare", ""),
    ] {
        assert_eq!(markers(db, file, ty(db, "lib", name)), expected, "{name}");
    }
}

#[test]
fn a_class_file_marker_is_known_by_name_where_no_library_declares_it() {
    let (_dir, db, file) = library(&[
        ClassFile {
            annotations: &["kotlin/DslMarker"],
            ..ClassFile::annotation("lib/Mark")
        },
        ClassFile {
            annotations: &["other/DslMarker"],
            ..ClassFile::annotation("lib/Other")
        },
        ClassFile {
            annotations: &["lib/Mark"],
            ..ClassFile::class("lib/OnMark")
        },
        ClassFile {
            annotations: &["lib/Other"],
            ..ClassFile::class("lib/OnOther")
        },
    ]);
    let db = db.db();
    assert_eq!(markers(db, file, ty(db, "lib", "OnMark")), "lib.Mark");
    assert_eq!(markers(db, file, ty(db, "lib", "OnOther")), "");
}

#[test]
fn a_source_class_carries_the_markers_of_its_library_superclass() {
    let (_dir, mut db, _) = library(&[
        ClassFile::annotation("kotlin/DslMarker"),
        ClassFile {
            annotations: &["kotlin/DslMarker"],
            ..ClassFile::annotation("lib/Mark")
        },
        ClassFile {
            annotations: &["lib/Mark"],
            ..ClassFile::class("lib/Base")
        },
    ]);
    let (file, _) = db.add_kotlin("package p\nclass Sub : lib.Base()\n@lib.Mark class Own");
    db.seal_workspace();
    let db = db.db();
    assert_eq!(markers(db, file, ty(db, "p", "Sub")), "lib.Mark");
    assert_eq!(markers(db, file, ty(db, "p", "Own")), "lib.Mark");
}
