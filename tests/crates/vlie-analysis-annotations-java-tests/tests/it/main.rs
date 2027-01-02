// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated Java annotations analysis contract tests.

use std::sync::Arc;
use vlie_analysis_semantic_context::semantic::{SemanticCheck, run_semantic_checks};
use vlie_core::{JavaVersion, TargetVersions};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_salsa::{CompilerOptions, DiagnosticsConfig, JavacOptions, LanguageVersions, SourceFile};
use vlie_test_mocks::TestDb;
use vlie_test_support as _;

fn enable(db: &mut TestDb, kinds: &[DiagnosticKind]) {
    let config = DiagnosticsConfig::new(
        db.db(),
        Default::default(),
        Default::default(),
        kinds
            .iter()
            .map(|kind| (kind.code().to_string(), kind.default_severity()))
            .collect(),
        Default::default(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(config);
}

fn disable(db: &mut TestDb, kinds: &[DiagnosticKind]) {
    let config = DiagnosticsConfig::new(
        db.db(),
        kinds.iter().map(|kind| kind.code().to_string()).collect(),
        Default::default(),
        Default::default(),
        Default::default(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(config);
}

fn set_java_release(db: &mut TestDb, java: u8, preview: bool) {
    let versions = TargetVersions {
        java: JavaVersion(java),
        java_compiler: JavaVersion(java.max(25)),
        java_preview: preview,
        ..Default::default()
    };
    let input = LanguageVersions::new(db.db(), Default::default(), versions);
    db.db_mut().set_language_versions(input);
}

fn set_javac_flags(db: &mut TestDb, flags: &[&str]) {
    let args: Vec<String> = flags.iter().map(|flag| (*flag).to_string()).collect();
    let options = CompilerOptions::new(
        db.db(),
        Default::default(),
        Default::default(),
        Arc::new(JavacOptions::parse(&args)),
        Default::default(),
        Arc::default(),
    );
    db.db_mut().set_compiler_options(options);
}

fn profile_class_bytes(internal_name: &str, profile: u8) -> Vec<u8> {
    let push_utf8 = |out: &mut Vec<u8>, text: &str| {
        out.push(1);
        out.extend(u16::try_from(text.len()).expect("small utf8").to_be_bytes());
        out.extend_from_slice(text.as_bytes());
    };
    let mut pool = Vec::new();
    push_utf8(&mut pool, internal_name); // #1
    pool.extend([7, 0, 1]); // #2 Class(#1)
    push_utf8(&mut pool, "java/lang/Object"); // #3
    pool.extend([7, 0, 3]); // #4 Class(#3)
    push_utf8(&mut pool, "RuntimeInvisibleAnnotations"); // #5
    push_utf8(&mut pool, "Ljdk/Profile+Annotation;"); // #6
    push_utf8(&mut pool, "value"); // #7
    pool.push(3); // #8 Integer(profile)
    pool.extend(i32::from(profile).to_be_bytes());

    let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE, 0x00, 0x00, 0x00, 0x34, 0x00, 0x09];
    bytes.extend(pool);
    bytes.extend(0x0021u16.to_be_bytes()); // access_flags
    bytes.extend(2u16.to_be_bytes()); // this_class
    bytes.extend(4u16.to_be_bytes()); // super_class
    bytes.extend(0u16.to_be_bytes()); // interfaces_count
    bytes.extend(0u16.to_be_bytes()); // fields_count
    bytes.extend(0u16.to_be_bytes()); // methods_count
    bytes.extend(1u16.to_be_bytes()); // attributes_count
    bytes.extend(5u16.to_be_bytes()); // RuntimeInvisibleAnnotations
    bytes.extend(11u32.to_be_bytes()); // attribute_length
    bytes.extend(1u16.to_be_bytes()); // num_annotations
    bytes.extend(6u16.to_be_bytes()); // Ljdk/Profile+Annotation;
    bytes.extend(1u16.to_be_bytes()); // num_element_value_pairs
    bytes.extend(7u16.to_be_bytes()); // "value"
    bytes.push(b'I'); // int tag
    bytes.extend(8u16.to_be_bytes()); // #8
    bytes
}

fn check(db: &TestDb, file: SourceFile, rule: impl SemanticCheck + 'static) -> Vec<Diagnostic> {
    run_semantic_checks(db.db(), file, &[Box::new(rule)]).to_vec()
}

fn fixture(source: &str) -> (TestDb, SourceFile) {
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    (db, file)
}

fn findings(source: &str, rule: impl SemanticCheck + 'static) -> Vec<Diagnostic> {
    let (mut db, file) = fixture(source);
    enable(&mut db, rule.codes());
    check(&db, file, rule)
}

fn kinds(found: &[Diagnostic]) -> Vec<DiagnosticKind> {
    found.iter().map(|d| d.kind).collect()
}

fn at<'a>(source: &'a str, diagnostic: &Diagnostic) -> &'a str {
    source[diagnostic.range].trim()
}

mod annotation_values;
mod annotation_values_constants;
mod annotation_values_elements;
mod annotation_values_folding;
mod annotation_values_invalidation;
mod annotation_values_names;
mod annotation_values_scopes;
mod annotations;
mod annotations_boundaries;
mod annotations_cycles;
mod annotations_repeatable;
mod annotations_targets;
mod annotations_type_use;
mod annotations_uses;
mod deprecation;
mod deprecation_boundaries;
mod deprecation_elements_and_profiles;
mod deprecation_imports_and_ineffective;
mod deprecation_overrides;
