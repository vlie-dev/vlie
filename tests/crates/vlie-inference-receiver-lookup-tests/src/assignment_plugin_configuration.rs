// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{context, kotlin};
use vlie_declaration_index::resolve_type_id;
use vlie_hir_queries::Expr;
use vlie_inference_receiver_lookup::assignment_plugin_configuration::*;

#[test]
fn no_compilation_assignment_plugin_defaults_to_unconfigured() {
    let (fixture, file) = kotlin("fun f() {}");
    let ctx = context(fixture.db(), file, 0, 0);
    assert!(!is_configured(&ctx));
}

#[test]
fn source_annotation_matches_resolved_fqn_and_rejects_other_names() {
    let (fixture, file) = kotlin(
        "package p\nclass Owner { annotation class Mark }\n@Owner.Mark class Target\nfun f() {}",
    );
    let db = fixture.db();
    let ctx = context(db, file, 2, 0);
    let class = resolve_type_id(db, "p", "Target").unwrap();
    let source = db.lookup_file(file).unwrap();
    let tree = ctx.declarations(source);
    let target = vlie_declaration_index::class_item_for_fqn(tree, &class.fqn(db)).unwrap();
    let annotation = target.annotations.first().expect("annotated class");
    assert!(matches_source_annotation(
        &ctx,
        class,
        annotation,
        "p.Owner.Mark"
    ));
    assert!(!matches_source_annotation(
        &ctx,
        class,
        annotation,
        "other.Owner.Mark"
    ));
    assert!(!matches_source_annotation(
        &ctx, class, annotation, "p.Mark"
    ));
}

#[test]
fn written_safe_call_points_at_the_inner_access() {
    let (fixture, file) = kotlin("fun f(s: String?) = s?.length");
    let ctx = context(fixture.db(), file, 0, 0);
    let (safe, access) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::SafeCall { call, .. } => Some((id, *call)),
            _ => None,
        })
        .expect("safe call lowered");
    assert_eq!(written(&ctx, safe), access);
    assert_eq!(written(&ctx, access), access);
}

#[test]
fn assignment_configuration_follows_the_file_compilation() {
    use std::{collections::BTreeMap, sync::Arc};
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};
    let (mut fixture, file) = kotlin("fun f() {}");
    let compilation = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    for (argument, expected) in [
        ("plugin:example:annotation=a.Assign", false),
        (
            "plugin:org.jetbrains.kotlin.assignment:annotation=a.Assign",
            true,
        ),
    ] {
        let options = KotlincOptions::parse(&["-P".into(), argument.into()]);
        let table = FileCompilations::new(
            fixture.db(),
            BTreeMap::from([(file, compilation.clone())]),
            BTreeMap::from([(
                compilation.clone(),
                Compilation {
                    kotlinc: Some(Arc::new(options)),
                    ..Default::default()
                },
            )]),
        );
        fixture.db_mut().set_file_compilations(table);
        assert_eq!(is_configured(&context(fixture.db(), file, 0, 0)), expected);
    }
}

#[test]
fn unresolved_source_annotations_use_written_package_and_import_identity() {
    let (fixture, file) = kotlin(
        "package p\nimport other.Imported\n@missing.Mark @Local @Imported class Target\nfun f() {}",
    );
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let class = resolve_type_id(db, "p", "Target").unwrap();
    let tree = ctx.declarations(db.lookup_file(file).unwrap());
    let target = vlie_declaration_index::class_item_for_fqn(tree, &class.fqn(db)).unwrap();
    assert_eq!(target.annotations.len(), 3);
    for (annotation, expected) in
        target
            .annotations
            .iter()
            .zip(["missing.Mark", "p.Local", "other.Imported"])
    {
        assert!(matches_source_annotation(&ctx, class, annotation, expected));
        assert!(!matches_source_annotation(
            &ctx,
            class,
            annotation,
            "wrong.Mark"
        ));
    }
}
