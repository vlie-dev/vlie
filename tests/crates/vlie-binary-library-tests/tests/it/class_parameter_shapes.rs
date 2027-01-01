// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_class_file::class_parser::*;

/// A class file named `Test`, extending `Object`, with access flags
/// `flags` at version `major.0`, one method `test()V` with
/// `method_flags` and no code, and the class attribute bytes `attribute`
/// named by the constant pool's entry 7 when given. The pool holds the
/// UTF-8 entries `extra` from index 8 on.
fn class_bytes(
    major: u16,
    flags: u16,
    method_flags: u16,
    attribute: Option<(&str, &[u8])>,
    extra: &[&str],
) -> Vec<u8> {
    let mut pool: Vec<Vec<u8>> = Vec::new();
    let utf8 = |s: &str| {
        let mut e = vec![1];
        e.extend((s.len() as u16).to_be_bytes());
        e.extend(s.as_bytes());
        e
    };
    pool.push(utf8("Test"));
    pool.push(vec![7, 0, 1]);
    pool.push(utf8("java/lang/Object"));
    pool.push(vec![7, 0, 3]);
    pool.push(utf8("test"));
    pool.push(utf8("()V"));
    pool.push(utf8(attribute.map_or("Unused", |(name, _)| name)));
    for s in extra {
        pool.push(utf8(s));
    }
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0];
    out.extend(major.to_be_bytes());
    out.extend((pool.len() as u16 + 1).to_be_bytes());
    for entry in &pool {
        out.extend(entry);
    }
    out.extend(flags.to_be_bytes());
    out.extend([0, 2, 0, 4, 0, 0, 0, 0, 0, 1]);
    out.extend(method_flags.to_be_bytes());
    out.extend([0, 5, 0, 6, 0, 0]);
    match attribute {
        Some((_, bytes)) => {
            out.extend([0, 1, 0, 7]);
            out.extend((bytes.len() as u32).to_be_bytes());
            out.extend(bytes);
        }
        None => out.extend([0, 0]),
    }
    out
}

#[test]
fn class_read_guard_links_each_annotated_method_once() {
    let mut bytes = class_bytes(61, 0x21, 1, None, &["RuntimeVisibleAnnotations", "LA;"]);
    bytes.truncate(bytes.len() - 4);
    bytes.extend([0, 1, 0, 8, 0, 0, 0, 6, 0, 1, 0, 9, 0, 0, 0, 0]);
    let mut stub = parse_class_from_bytes(&bytes).unwrap();
    // Two metadata functions name the one annotated test()V.
    vlie_metadata_kotlin::kotlin_metadata::enrich_class_stub_with_kotlin_metadata_with_discarded(
        &mut stub,
        vlie_metadata_kotlin::kotlin_metadata::MetadataAnnotation {
            kind: 1,
            data1: vec![format!(
                "\0\0{}",
                "\x4a\x06\x10\0\x1a\x02\x30\x01".repeat(2)
            )],
            data2: vec!["test".into(), "kotlin/Unit".into()],
            ..Default::default()
        },
        &[],
    );
    read_kotlin_binary_annotations(&read_class(&bytes).unwrap(), &mut stub);
    let counts: Vec<_> = stub
        .members
        .iter()
        .map(|m| {
            m.kotlin_info
                .as_ref()
                .unwrap()
                .function()
                .unwrap()
                .annotations
                .len()
        })
        .collect();
    assert_eq!(counts, [1, 0]);
}

#[test]
fn a_long_in_the_last_slot_ends_the_pool() {
    let count = u16::MAX;
    let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 61];
    bytes.extend(count.to_be_bytes());
    for _ in 1..count - 1 {
        bytes.extend([1, 0, 0]);
    }
    bytes.extend([5, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(invalid_utf8_in_pool(&bytes), Some(false));
    assert!(
        read_class(&bytes)
            .unwrap_err()
            .to_string()
            .contains("slot count")
    );
}

/// The fixtures in `tests/fixtures/inner` are javac 25's output, with
/// `--add-exports java.base/jdk.internal=ALL-UNNAMED`, for
///
/// ```java
/// public class Outer {
///     public class Plain { public Plain(int x) {} }
///     public class SelfTyped { public SelfTyped(Outer other) {} }
///     public class Identity {
///         public Identity(int x, @jdk.internal.RequiresIdentity Object key) {}
///     }
/// }
/// public class GenericOuter<T> {
///     public class Generic { public Generic(T value) {} }
/// }
/// ```
fn inner_fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/inner")
        .join(format!("{name}.class"));
    std::fs::read(&path).unwrap()
}

/// An attribute that annotates every descriptor parameter, the
/// enclosing instance included, drops the entry `MethodParameters`
/// marks mandated.
#[test]
fn requires_identity_counts_an_annotated_enclosing_instance() {
    use cafebabe::attributes::{AttributeData, ParameterAnnotation};
    let bytes = inner_fixture("Outer$Identity");
    let mut class_file = cafebabe::parse_class(&bytes).unwrap();
    let ctor = class_file
        .methods
        .iter_mut()
        .find(|m| m.name == "<init>")
        .unwrap();
    for attr in &mut ctor.attributes {
        if let AttributeData::RuntimeVisibleParameterAnnotations(params) = &mut attr.data {
            params.insert(
                0,
                ParameterAnnotation {
                    annotations: Vec::new(),
                },
            );
        }
    }
    let (member, generic) = parse_method(ctor, Some("Outer"), "Outer$Plain", false).unwrap();
    let shape = MethodShape::of(ctor, &member, generic, false, false);
    assert_eq!(shape.arity, 2);
    assert_eq!(shape.descriptor_arity, 3);
    assert_eq!(identity_params(&ctor.attributes, &shape), vec![1]);
}

/// A shape with no `MethodParameters`, as a class compiled without
/// `-parameters` by an older javac has.
fn shape(arity: usize, descriptor_arity: usize) -> MethodShape {
    MethodShape {
        arity,
        descriptor_arity,
        type_is_descriptor: arity == descriptor_arity,
        constructor: true,
        owner_enum: false,
        owner_local: false,
        hidden: None,
    }
}

/// A local class's constructor takes its enclosing instance first and
/// its captured variables last, so an attribute annotating only the
/// declared parameters starts after the enclosing instance, not at the
/// descriptor's end, as javac's `ClassReader` places it.
#[test]
fn a_local_class_constructor_annotates_from_after_its_enclosing_instance() {
    // `(Outer this$0, Object declared, int captured)`, one entry.
    let local = MethodShape {
        owner_local: true,
        ..shape(3, 3)
    };
    assert_eq!(parameter_annotation_slots(1, &local), [Some(1)]);
    // An enum's constructor leads with its name and ordinal.
    let enum_ctor = MethodShape {
        owner_enum: true,
        ..shape(3, 3)
    };
    assert_eq!(parameter_annotation_slots(1, &enum_ctor), [Some(2)]);
    // A method of a member class has no heuristic: javac drops them.
    let method = MethodShape {
        constructor: false,
        ..shape(2, 2)
    };
    assert!(parameter_annotation_slots(1, &method).is_empty());
    // With `MethodParameters`, a hidden captured variable trailing the
    // declared parameter is skipped, wherever it sits.
    let flagged = MethodShape {
        owner_local: true,
        hidden: Some(vec![true, false, true]),
        ..shape(3, 3)
    };
    assert_eq!(parameter_annotation_slots(1, &flagged), [Some(1)]);
    assert_eq!(
        parameter_annotation_slots(
            3,
            &MethodShape {
                arity: 1,
                ..flagged
            }
        ),
        [None, Some(0), None]
    );
}

/// A class file with one method `m` of `descriptor` whose body is a
/// `return` and whose `LocalVariableTable` holds `locals`, each a name
/// and the slot it is live in from the first instruction.
fn debug_class_bytes(
    method_flags: u16,
    method: &str,
    descriptor: &str,
    locals: &[(&str, u16)],
) -> Vec<u8> {
    let utf8 = |s: &str| {
        let mut e = vec![1];
        e.extend((s.len() as u16).to_be_bytes());
        e.extend(s.as_bytes());
        e
    };
    let mut pool = vec![
        utf8("p/Box"),
        vec![7, 0, 1],
        utf8("java/lang/Object"),
        vec![7, 0, 3],
        utf8(method),
        utf8(descriptor),
        utf8("Code"),
        utf8("LocalVariableTable"),
        utf8("I"),
    ];
    pool.extend(locals.iter().map(|(name, _)| utf8(name)));
    let mut table = (locals.len() as u16).to_be_bytes().to_vec();
    for (i, (_, slot)) in locals.iter().enumerate() {
        table.extend([0, 0, 0, 1]);
        table.extend((10 + i as u16).to_be_bytes());
        table.extend(9u16.to_be_bytes());
        table.extend(slot.to_be_bytes());
    }
    let mut code = vec![0, 2, 0, 8, 0, 0, 0, 1, 0xB1, 0, 0, 0, 1];
    code.extend(8u16.to_be_bytes());
    code.extend((table.len() as u32).to_be_bytes());
    code.extend(&table);
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 69];
    out.extend((pool.len() as u16 + 1).to_be_bytes());
    for entry in &pool {
        out.extend(entry);
    }
    out.extend(0x0021u16.to_be_bytes());
    out.extend([0, 2, 0, 4, 0, 0, 0, 0, 0, 1]);
    out.extend(method_flags.to_be_bytes());
    out.extend([0, 5, 0, 6, 0, 1, 0, 7]);
    out.extend((code.len() as u32).to_be_bytes());
    out.extend(code);
    out.extend([0, 0]);
    out
}

/// An inner class's constructor takes its enclosing instance first in
/// the descriptor, so its debug names start after `this$0`.
#[test]
fn an_inner_constructor_takes_its_debug_names_after_the_enclosing_instance() {
    let bytes = debug_class_bytes(
        0x0001,
        "<init>",
        "(Lp/Outer;I)V",
        &[("this$0", 1), ("size", 2)],
    );
    let class_file = cafebabe::parse_class(&bytes).unwrap();
    let (member, _) = parse_method(
        &class_file.methods[0],
        Some("p.Outer"),
        "p.Outer$Box",
        false,
    )
    .unwrap();
    assert_eq!(member.signature.param_types.len(), 1);
    assert_eq!(
        member.signature.param_names.as_ref(),
        [Some(SmolStr::new("size"))]
    );
}
