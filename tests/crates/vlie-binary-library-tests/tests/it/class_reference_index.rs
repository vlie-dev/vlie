// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_class_file::class_references::{ClassReferences, Collector, top_level_class_key};

/// A class file's header and constant pool, of the text entries
/// `texts`, a class entry that names the first, and a long before them.
fn pool(texts: &[&str]) -> Vec<u8> {
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 69];
    out.extend((texts.len() as u16 + 4).to_be_bytes());
    out.extend([5, 0, 0, 0, 0, 0, 0, 0, 1]);
    out.extend([7, 0, 4]);
    for text in texts {
        out.push(1);
        out.extend((text.len() as u16).to_be_bytes());
        out.extend(text.as_bytes());
    }
    out
}

fn named(texts: &[&str], names: &[&str]) -> Vec<bool> {
    let mut collector = Collector::default();
    collector.class_file(&pool(texts));
    let found = collector.finish();
    names
        .iter()
        .map(|name| found.may_name(top_level_class_key(name)))
        .collect()
}

#[test]
fn every_form_of_a_class_name_is_read() {
    let texts = [
        "Super",
        "(IJLq/Param;[Lq/Element;)Lq/Return;",
        "<T:Lq/Bound;:Lq/Face;>Lq/Gen<-Lq/Lower;*+[Lq/Upper;>.Inner;^Lq/Thrown;",
        "Lq/Outer$Nested;",
        "q/Metadata.Nested",
        "(LUnnamed;)V",
        "plain words, and a.dotted.Name",
    ];
    let names = [
        "Super",
        "q/Param",
        "q/Element",
        "q/Return",
        "q/Bound",
        "q/Face",
        "q/Gen",
        "q/Lower",
        "q/Upper",
        "q/Thrown",
        "q/Outer",
        "q/Metadata",
        "Unnamed",
    ];
    assert_eq!(named(&texts, &names), [true; 13]);
    assert_eq!(named(&texts, &["q/Other", "Inner", "Name"]), [false; 3]);
}

#[test]
fn an_archives_own_classes_are_left_out() {
    let mut collector = Collector::default();
    collector.declare("q.Own$Nested");
    collector.class_file(&pool(&["q/Own", "Lq/Outside;"]));
    let found = collector.finish();
    assert!(!found.may_name(top_level_class_key("q/Own")));
    assert!(found.may_name(top_level_class_key("q/Outside$Nested")));
}

#[test]
fn what_cannot_be_read_may_name_any_class() {
    let mut klib = Collector::default();
    klib.class_file(&pool(&["p/Before"]));
    klib.open();
    klib.class_file(&pool(&["p/After"]));
    let klib = klib.finish();
    assert!(klib.may_name(top_level_class_key("q/Any")));
    let mut empty_open = Collector::default();
    empty_open.open();
    assert_eq!(klib, empty_open.finish());
    let joined = ClassReferences::joined([&ClassReferences::default(), &klib]);
    assert!(joined.may_name(top_level_class_key("q/Any")));
    // A cut-off pool names nothing.
    let mut cut = Collector::default();
    cut.class_file(&pool(&["q/A"])[..12]);
    assert_eq!(cut.finish(), ClassReferences::default());
}
