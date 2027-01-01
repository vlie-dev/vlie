// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Property tests for the class-file reader (REQ-9441): any byte string, a
//! truncated or corrupted real class file among them, yields a stub or an
//! error, never a panic, because the reader faces every jar on a user's
//! classpath.

use std::sync::OnceLock;

use proptest::prelude::*;
use proptest::test_runner::RngSeed;

use crate::mutation::{apply, archive_entries, edits, fixture};

/// A minimal valid class file header: magic, version 69 (Java 25), and an
/// empty constant pool count, so mutations start close to real input.
const HEADER: &[u8] = &[0xCA, 0xFE, 0xBA, 0xBE, 0x00, 0x00, 0x00, 0x45, 0x00, 0x01];

/// Every class file of the fixture archives that holds Java or Kotlin
/// classes with generic signatures, annotations or Kotlin metadata.
fn classes() -> &'static [Vec<u8>] {
    static CLASSES: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    CLASSES.get_or_init(|| {
        [
            "java-fixtures.jar",
            "kotlin-fixtures.jar",
            "kotlin-legacy-1.0.jar",
            "kotlin-callables.jar",
            "kotlin-overrides.jar",
        ]
        .iter()
        .flat_map(|jar| archive_entries(&fixture(jar), ".class"))
        .map(|(_, bytes)| bytes)
        .collect()
    })
}

proptest! {
    #[test]
    fn reader_never_panics_on_arbitrary_bytes(bytes in prop::collection::vec(any::<u8>(), 0..512)) {
        let _ = vlie_class_file::parse_class_from_bytes(&bytes);
    }

    #[test]
    fn reader_never_panics_on_a_mutated_class_header(
        tail in prop::collection::vec(any::<u8>(), 0..256),
        flip in 0usize..10,
    ) {
        let mut bytes = HEADER.to_vec();
        bytes[flip] ^= 0x5A;
        bytes.extend(tail);
        let _ = vlie_class_file::parse_class_from_bytes(&bytes);
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: RngSeed::Fixed(9441),
        ..ProptestConfig::default()
    })]

    #[test]
    fn reader_never_panics_on_a_mutated_real_class(
        class in prop::sample::select(classes()),
        edits in edits(),
    ) {
        let bytes = apply(&class, &edits);
        let _ = vlie_class_file::parse_class_from_bytes(&bytes);
        let _ = vlie_binary_archives::module_descriptor_from_class_bytes(&bytes);
    }
}

/// The class file `Test` with the class attributes `attributes`, each a name
/// and its bytes. Entry 1 of the constant pool is `Test`, and entry 3 is `LA;`.
fn class_with(attributes: &[(&str, &[u8])]) -> Vec<u8> {
    let mut pool: Vec<Vec<u8>> = Vec::new();
    let utf8 = |text: &str| {
        let mut entry = vec![1];
        let length = u16::try_from(text.len()).expect("a short name");
        entry.extend(length.to_be_bytes());
        entry.extend(text.as_bytes());
        entry
    };
    pool.push(utf8("Test"));
    pool.push(vec![7, 0, 1]);
    pool.push(utf8("LA;"));
    pool.extend(attributes.iter().map(|(name, _)| utf8(name)));
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65];
    let pool_count = u16::try_from(pool.len() + 1).expect("a small constant pool");
    out.extend(pool_count.to_be_bytes());
    out.extend(pool.concat());
    // Public and super, class #2, no superclass, interfaces, fields or methods.
    out.extend([0, 0x21, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0]);
    let attribute_count = u16::try_from(attributes.len()).expect("a few attributes");
    out.extend(attribute_count.to_be_bytes());
    for (slot, (_, bytes)) in (4u16..).zip(attributes) {
        out.extend(slot.to_be_bytes());
        let length = u32::try_from(bytes.len()).expect("an attribute's length has 32 bits");
        out.extend(length.to_be_bytes());
        out.extend(*bytes);
    }
    out
}

/// `depth` attributes named by the constant pool's entry 4, each the only
/// attribute of the one around it, whose bytes start with `before`.
fn nested_attributes(before: &[u8], depth: usize) -> Vec<u8> {
    // From the innermost out, each attribute's bytes end with the inner one.
    let level = before.len() + 8;
    let mut out = Vec::with_capacity(level * depth);
    for inner in (0..depth).rev() {
        out.extend(before);
        let count = u16::from(inner > 0);
        out.extend(count.to_be_bytes());
        if inner > 0 {
            let length = u32::try_from(level * (inner - 1) + before.len() + 2)
                .expect("an attribute's length has 32 bits");
            out.extend([0, 4]);
            out.extend(length.to_be_bytes());
        }
    }
    out
}

/// A class file states how deep its annotations and attributes nest, and the
/// reader recurses into them, so one nested past what a compiler writes is
/// refused and doesn't end the process.
#[test]
fn a_deeply_nested_attribute_is_refused() {
    const DEPTH: usize = 200_000;
    let mut arrays = b"[\0\x01".repeat(DEPTH);
    arrays.extend([b's', 0, 1]);
    // One annotation `@A(Test = {{...}})`.
    let mut annotation = vec![0, 1, 0, 3, 0, 1, 0, 1];
    annotation.extend(&arrays);
    // One annotation of the first of two parameters, where the file ends, and
    // one of the class's supertype.
    let mut parameter = vec![2];
    parameter.extend(&annotation);
    let mut on_type = vec![0, 1, 0x10, 0, 0, 0];
    on_type.extend(&annotation[2..]);
    // `@A(Test = @A(Test = ...))`.
    let mut annotations = vec![0, 1, 0, 3, 0, 1, 0, 1];
    annotations.extend(b"@\0\x03\0\x01\0\x01".repeat(DEPTH));
    annotations.extend([b's', 0, 1]);
    let cases: [(&str, Vec<u8>); 7] = [
        ("AnnotationDefault", arrays),
        ("RuntimeVisibleAnnotations", annotation),
        ("RuntimeInvisibleAnnotations", annotations),
        ("RuntimeVisibleParameterAnnotations", parameter),
        ("RuntimeVisibleTypeAnnotations", on_type),
        // Code without instructions or handlers, and one record component.
        ("Code", nested_attributes(&[0; 10], DEPTH)),
        ("Record", nested_attributes(&[0, 1, 0, 1, 0, 3], DEPTH)),
    ];
    for (name, bytes) in cases {
        let error = vlie_class_file::parse_class_from_bytes(&class_with(&[(name, &bytes)]))
            .expect_err(name)
            .to_string();
        assert!(error.contains("nest"), "{name}: {error}");
    }
}

/// An array of annotation values that states more elements than the class
/// file holds is refused before memory is set aside for them.
#[test]
fn an_annotation_that_runs_past_its_attribute_is_refused() {
    let arrays = b"[\xFF\xFF".repeat(20);
    let class = class_with(&[("AnnotationDefault", &arrays)]);
    assert!(vlie_class_file::parse_class_from_bytes(&class).is_err());
}

/// Every shape an annotation has in a class file is read: each kind of
/// element value and each kind of type annotation target.
#[test]
fn annotations_of_every_shape_are_read() {
    // `@A(Test = {"Test", A.class, LA;.Test, @A})`.
    let annotation = [
        0, 3, 0, 1, 0, 1, b'[', 0, 4, b's', 0, 1, b'c', 0, 3, b'e', 0, 3, 0, 1, b'@', 0, 3, 0, 0,
    ];
    let targets: [&[u8]; 9] = [
        &[0x00, 0],
        &[0x10, 0, 0],
        &[0x11, 0, 0],
        &[0x13],
        &[0x16, 0],
        &[0x17, 0, 0],
        &[0x40, 0, 1, 0, 0, 0, 0, 0, 0],
        &[0x43, 0, 0],
        &[0x47, 0, 0, 0],
    ];
    let mut on_types = vec![0, 9];
    for target in targets {
        on_types.extend(target);
        on_types.extend([1, 0, 0]);
        on_types.extend(annotation);
    }
    let plain = [&[0, 1][..], &annotation].concat();
    let class = class_with(&[
        ("RuntimeInvisibleAnnotations", &plain),
        ("RuntimeInvisibleTypeAnnotations", &on_types),
    ]);
    assert!(vlie_class_file::parse_class_from_bytes(&class).is_ok());
}
