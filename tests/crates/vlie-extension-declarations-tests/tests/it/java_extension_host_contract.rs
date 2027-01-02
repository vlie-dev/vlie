// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the declarations of a Java file owe the host of its plugins: an
//! unwind that says the revision is cancelled passes through, and a plugin
//! costs nothing for the classes it can't read.

use std::panic::{AssertUnwindSafe, resume_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(feature = "nightly-allocations")]
use salsa::Setter;
use vlie_extension_abi::PluginOutput;
use vlie_extension_declarations::extensions::java_declarations;
use vlie_item_tree::queries::item_tree;
use vlie_salsa::TestDb;
#[cfg(feature = "nightly-allocations")]
use vlie_salsa::{ExtensionConfigFile, ExtensionConfigFiles};
use vlie_test_mocks::MockExtensionHost;
#[cfg(feature = "nightly-allocations")]
use vlie_test_support::allocations::allocated_by;

use crate::support::*;

/// The host's cancellation interrupts the query and is never recorded as
/// a plugin failure. Retrying evaluates the class again.
#[test]
fn host_cancellation_propagates_through_declarations() {
    let (mut db, file) = TestDb::single_java("@p.Gen class C {}");
    let host = Arc::new(MockExtensionHost::new(vec![extension(
        "cancel",
        &["p.Gen"],
    )]));
    host.script("cancel", "C", Ok(PluginOutput::default()));
    install(&mut db, &host);
    let first = AtomicBool::new(true);
    host.during_call(move || {
        if first.swap(false, Ordering::Relaxed) {
            resume_unwind(Box::new(salsa::Cancelled::Local));
        }
    });
    let result = salsa::Cancelled::catch(AssertUnwindSafe(|| {
        java_declarations(db.db(), file).failures().len()
    }));
    assert!(matches!(result, Err(salsa::Cancelled::Local)));
    let declarations = java_declarations(db.db(), file);
    assert!(declarations.failures().is_empty());
    assert!(Arc::ptr_eq(&declarations.tree, item_tree(db.db(), file)));
}

/// The bytes the declarations of `source` take beyond those of the same file
/// without an extension, which `configured` gives a configuration file.
#[cfg(feature = "nightly-allocations")]
fn plugin_bytes(source: &str, configured: bool) -> u64 {
    let bytes = |annotations: &[&str]| {
        let (mut db, file) = TestDb::single_java(source);
        file.set_path(db.db_mut()).to("/repo/src/A.java".into());
        let mut info = extension("ext", annotations);
        if configured && !annotations.is_empty() {
            info.config_files = vec!["lombok.config".into()];
        }
        let host = Arc::new(MockExtensionHost::new(vec![info]));
        for class in (0..110).map(|i| format!("C{i}")).chain(["A".into()]) {
            host.script("ext", class, Ok(PluginOutput::default()));
        }
        install(&mut db, &host);
        let configs = ExtensionConfigFiles::new(
            db.db(),
            "/repo".into(),
            Arc::from([ExtensionConfigFile {
                dir: "/repo/src".into(),
                name: "lombok.config".into(),
                text: Arc::from("lombok.any = true\n"),
                imports: Box::default(),
            }]),
            Arc::from([]),
        );
        db.db_mut().set_extension_config_files(configs);
        vlie_declaration_index::source_nullability::normalized_java_declarations(db.db(), file);
        allocated_by(|| java_declarations(db.db(), file).tree.items.len()).1
    };
    bytes(&["p.Gen"]).saturating_sub(bytes(&[]))
}

#[test]
fn a_plugin_reads_only_the_classes_that_may_mention_its_annotations() {
    let source = "@p.Gen class A {} class B {} class C {}";
    let (mut db, file) = TestDb::single_java(source);
    let host = Arc::new(MockExtensionHost::new(vec![extension("ext", &["p.Gen"])]));
    host.script("ext", "A", Ok(PluginOutput::default()));
    install(&mut db, &host);
    assert!(java_declarations(db.db(), file).failures().is_empty());
    assert_eq!(host.recorded_calls(), [("ext".into(), "A".into())]);
    let (mut other, file) = TestDb::single_java("class A {} class B {}");
    let host = Arc::new(MockExtensionHost::new(vec![extension("ext", &["p.Gen"])]));
    install(&mut other, &host);
    assert!(java_declarations(other.db(), file).failures().is_empty());
    assert!(host.recorded_calls().is_empty());
}

#[test]
#[cfg(feature = "nightly-allocations")]
fn nightly_plugin_annotation_prefilter_allocation_growth() {
    let fields: String = (0..30).map(|i| format!("int f{i}; ")).collect();
    let classes = |n: usize| -> String {
        (0..n)
            .map(|i| format!("class C{i} {{ {fields} }}\n"))
            .collect()
    };
    // What a hundred more classes cost beside the same first lines.
    let growth = |head: &str, configured: bool| {
        plugin_bytes(&format!("{head}{}", classes(110)), configured)
            - plugin_bytes(&format!("{head}{}", classes(10)), configured)
    };
    // A configuration file shows the plugin every class.
    let every_class = growth("", true);
    let annotated = growth("@p.Gen class A {}\n", false);
    let unannotated = growth("", false);
    assert!(
        annotated * 10 < every_class,
        "one annotated class: {annotated}, every class: {every_class}"
    );
    // No annotation in the file, so not even its imports are read.
    assert!(
        unannotated * 10 < annotated,
        "no annotated class: {unannotated}, one: {annotated}"
    );
}
