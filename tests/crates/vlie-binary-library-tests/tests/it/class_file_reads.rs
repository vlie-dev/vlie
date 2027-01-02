// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_binary_declarations::{
    ClassKind, ClassStub, MemberKind, MemberSignature, MemberStub, Modality, TypeArg, TypeRef,
    Visibility,
};
use vlie_class_file::class_parser::{loaded_strings, read_class};
use vlie_class_file::{ParseError, parse_class_from_bytes};

const LDC: u8 = 0x12;
const LDC_W: u8 = 0x13;
const ARETURN: u8 = 0xB0;

// Offset of the class header in these generated fixtures, whose pool
// contains only UTF-8 strings and class-name references.
fn fixture_pool_end(bytes: &[u8]) -> usize {
    let count = u16::from_be_bytes([bytes[8], bytes[9]]);
    let mut at = 10;
    for _ in 1..count {
        match bytes[at] {
            1 => at += 3 + usize::from(u16::from_be_bytes([bytes[at + 1], bytes[at + 2]])),
            7 => at += 3,
            other => panic!("unexpected fixture pool tag {other}"),
        }
    }
    at
}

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

/// A class file header and a constant pool of `entries`, each one slot.
fn pool_bytes(entries: &[&[u8]]) -> Vec<u8> {
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 61];
    out.extend((entries.len() as u16 + 1).to_be_bytes());
    for entry in entries {
        out.extend(*entry);
    }
    out.extend([0; 14]);
    out
}

#[test]
fn class_read_guard_validates_enclosing_method_text() {
    for descriptor in [&[0xff][..], &[0xed, 0xa0, 0x80]] {
        let mut bytes = class_bytes(61, 0x21, 1, Some(("EnclosingMethod", &[0, 4, 0, 9])), &[]);
        let at = fixture_pool_end(&bytes);
        let mut entries = vec![1, 0, descriptor.len() as u8];
        entries.extend_from_slice(descriptor);
        entries.extend([12, 0, 5, 0, 8]);
        bytes.splice(at..at, entries);
        bytes[9] += 2;
        assert!(read_class(&bytes).is_err());
        // The bad byte has a lenient repair. A lone surrogate does
        // not represent a Unicode scalar and cannot be decoded.
        let parsed = parse_class_from_bytes(&bytes);
        if descriptor.len() == 1 {
            assert!(parsed.unwrap().read_notes.invalid_utf8);
        } else {
            assert!(parsed.is_err());
        }
    }
}

#[test]
fn class_read_guard_bounds_bootstrap_attribute_scans() {
    let count = 10_000u16;
    let mut bytes = class_bytes(61, 0x21, 1, None, &[]);
    let at = fixture_pool_end(&bytes);
    let mut entries = vec![12, 0, 5, 0, 6];
    entries.extend([18, 0, 0, 0, 8].repeat(usize::from(count)));
    bytes.splice(at..at, entries);
    bytes[8..10].copy_from_slice(&(count + 9).to_be_bytes());
    bytes.truncate(bytes.len() - 2);
    bytes.extend(count.to_be_bytes());
    bytes.extend([0, 7, 0, 0, 0, 0].repeat(usize::from(count)));
    assert!(
        matches!(read_class(&bytes), Err(ParseError::ParseFailed(message)) if message == "class file exceeds the expanded declaration limit")
    );
}

#[test]
fn class_read_guard_charges_descriptor_types_once_per_parameter() {
    let descriptor = format!("({})V", "Ljava/lang/Object;".repeat(200));
    let mut bytes = single_method_class_bytes("Test", 0x0101, &descriptor);
    let at = fixture_pool_end(&bytes);
    let mut names = Vec::new();
    let mut methods = Vec::new();
    for index in 7..337u16 {
        let name = format!("m{index}");
        names.extend([1, 0, name.len() as u8]);
        names.extend_from_slice(name.as_bytes());
        methods.extend([1, 1]);
        methods.extend(index.to_be_bytes());
        methods.extend([0, 6, 0, 0]);
    }
    bytes.splice(at..at, names);
    bytes[8..10].copy_from_slice(&337u16.to_be_bytes());
    bytes.truncate(bytes.len() - 12);
    bytes.extend(330u16.to_be_bytes());
    bytes.extend(methods);
    bytes.extend([0, 0]);
    assert_eq!(parse_class_from_bytes(&bytes).unwrap().members.len(), 330);
}

#[test]
fn class_read_guard_combines_flag_and_text_recovery() {
    let mut bytes = class_bytes(
        61,
        0x21,
        1,
        None,
        &["MethodParameters", "MethodParameters", "(I)V"],
    );
    bytes.truncate(bytes.len() - 5);
    // The method uses descriptor #10 and attribute name #8. Slot
    // #9 holds the same name but isn't referenced.
    bytes.extend([10, 0, 1, 0, 8, 0, 0, 0, 5, 1, 0, 5, 0, 1, 0, 0]);
    let normal = parse_class_from_bytes(&bytes);
    bytes[13] = 0xff;
    let recovered = parse_class_from_bytes(&bytes);
    assert_eq!(normal.unwrap().fqn, "Test");
    assert_eq!(recovered.unwrap().fqn, "?est");
}

#[test]
fn class_read_guard_preserves_jvm_class_names_in_method_descriptors() {
    let bytes = single_method_class_bytes("Test", 1, "(Lp/Paren)Name;I)V");
    let stub = parse_class_from_bytes(&bytes).unwrap();
    let method = &stub.members[0].signature;
    assert_eq!(
        method.param_types,
        [TypeRef::simple("p.Paren)Name"), TypeRef::simple("int")]
    );
    assert_eq!(method.return_type, Some(TypeRef::simple("void")));
}

#[test]
fn class_read_guard_bounds_repeated_text_before_annotation_decoding() {
    let text = "a".repeat(32 * 1024);
    let mut annotation = vec![0, 1, 0, 8, 0, 1, 0, 5, b'['];
    annotation.extend(2050u16.to_be_bytes());
    for _ in 0..2050 {
        annotation.extend([b's', 0, 9]);
    }
    let bytes = class_bytes(
        61,
        0x21,
        1,
        Some(("RuntimeVisibleAnnotations", &annotation)),
        &["LA;", &text],
    );
    assert!(read_class(&bytes).is_err());
    // The same bytes in an opaque attribute are not pool references.
    let opaque = class_bytes(61, 0x21, 1, Some(("Opaque", &annotation)), &["LA;", &text]);
    assert!(read_class(&opaque).is_ok());
}

#[test]
fn class_read_guard_bounds_annotation_recursion_and_nested_attributes() {
    let mut value = [b'[', 0, 1].repeat(33);
    value.extend([b's', 0, 5]);
    let default = class_bytes(61, 0x21, 1, Some(("AnnotationDefault", &value)), &[]);
    let mut code = vec![0; 10];
    code.extend([0, 1, 0, 7, 0, 0, 0, 12]);
    code.extend([0; 12]);
    let nested = class_bytes(61, 0x21, 1, Some(("Code", &code)), &[]);
    let truncated = class_bytes(61, 0x21, 1, Some(("AnnotationDefault", b"[")), &[]);
    for (bytes, reason) in [
        (default, "annotation values nest more than 32 deep"),
        (nested, "Code and Record attributes cannot be nested"),
        (truncated, "invalid class structure"),
    ] {
        assert!(matches!(
            read_class(&bytes),
            Err(ParseError::ParseFailed(message)) if message == reason
        ));
    }
}

#[test]
fn class_read_guard_requires_both_slots_of_a_long_or_double() {
    let mut bytes = class_bytes(61, 0x21, 1, None, &[]);
    let at = fixture_pool_end(&bytes);
    bytes.splice(at..at, [5, 0, 0, 0, 0, 0, 0, 0, 0]);
    bytes[9] += 1;
    assert!(read_class(&bytes).is_err());
    bytes[9] += 1;
    assert!(read_class(&bytes).is_ok());
}

#[test]
fn a_switch_count_in_the_code_asks_for_no_memory() {
    // `lookupswitch` with 0x7FFF_FFFF pairs, in the code of `test()V`.
    let mut code = vec![0, 1, 0, 1, 0, 0, 0, 12];
    code.extend([0xAB, 0, 0, 0, 0, 0, 0, 0, 0x7F, 0xFF, 0xFF, 0xFF]);
    code.extend([0, 0, 0, 0]);
    let mut bytes = class_bytes(61, 0x21, 0x0001, None, &["Code"]);
    // Give the method, which ends in no attribute, the `Code` entry.
    let count_at = bytes.len() - 4;
    assert_eq!(bytes[count_at..], [0, 0, 0, 0]);
    bytes.truncate(count_at);
    bytes.extend([0, 1, 0, 8]);
    bytes.extend((code.len() as u32).to_be_bytes());
    bytes.extend(code);
    bytes.extend([0, 0]);
    let stub = parse_class_from_bytes(&bytes).unwrap();
    assert_eq!(stub.fqn.as_str(), "Test");
}

#[test]
fn incomplete_bundle_instructions_do_not_supply_partial_pairs() {
    let bytes = pool_bytes(&[&[1, 0, 1, b'a'], &[8, 0, 1]]);
    for code in [
        &[LDC, 2, LDC, 2, LDC][..],
        &[LDC, 2, LDC, 9, LDC, 2, ARETURN],
        &[LDC, 2, LDC, 2, 0xAA],
        &[LDC, 2, ARETURN],
        &[LDC, 2, LDC, 2, 0x11, ARETURN],
    ] {
        assert!(loaded_strings(&bytes, code).is_none());
    }
}

#[test]
fn loaded_strings_follow_the_instructions() {
    let bytes = pool_bytes(&[&[1, 0, 1, b'a'], &[8, 0, 1]]);
    // `sipush` with operands that look like `ldc #2`, then `ldc #2`,
    // `ldc_w #2` and `areturn`.
    let code = [0x11, LDC, 2, LDC, 2, LDC_W, 0, 2, ARETURN];
    assert_eq!(loaded_strings(&bytes, &code).unwrap(), ["a", "a"]);
}

/// The class file of the class `class`, whose `getName()` loads the
/// string spelled by the modified UTF-8 `name` with `ldc` or `ldc_w`.
fn named_class(class: &[u8], name: &[u8], wide: bool) -> Vec<u8> {
    let utf8 = |text: &[u8]| {
        let mut entry = vec![1];
        entry.extend((text.len() as u16).to_be_bytes());
        entry.extend(text);
        entry
    };
    let entries = [
        utf8(class),
        vec![7, 0, 1],
        utf8(b"getName"),
        utf8(b"()Ljava/lang/String;"),
        utf8(b"Code"),
        utf8(name),
        vec![8, 0, 6],
    ];
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 61, 0, 8];
    out.extend(entries.concat());
    // Public and super, class #2, no superclass, interfaces or fields.
    out.extend([0, 0x21, 0, 2, 0, 0, 0, 0, 0, 0]);
    let code: &[u8] = if wide {
        &[LDC_W, 0, 7, ARETURN]
    } else {
        &[LDC, 7, ARETURN]
    };
    let mut attribute = vec![0, 1, 0, 1];
    attribute.extend((code.len() as u32).to_be_bytes());
    attribute.extend(code);
    attribute.extend([0, 0, 0, 0]);
    // One method, `public getName`, with one attribute, `Code`.
    out.extend([0, 1, 0, 1, 0, 3, 0, 4, 0, 1, 0, 5]);
    out.extend((attribute.len() as u32).to_be_bytes());
    out.extend(attribute);
    out.extend([0, 0]);
    out
}

#[test]
fn a_constant_name_is_decoded_as_a_jvm_string() {
    // A supplementary character is a surrogate pair of three bytes each,
    // and NUL is two bytes.
    let name = b"a\xED\xA0\xBD\xED\xB8\x80\xC0\x80b";
    for wide in [false, true] {
        // A class name that isn't UTF-8 takes the lenient reading.
        for class in [&b"Test"[..], &b"Te\xFFt"[..]] {
            let stub = parse_class_from_bytes(&named_class(class, name, wide)).unwrap();
            assert_eq!(stub.constant_name.as_deref(), Some("a\u{1F600}\0b"));
        }
        // A malformed name is read only by the lenient reading, as `?`.
        let malformed = |class: &[u8]| {
            let bytes = named_class(class, b"a\xFFb", wide);
            parse_class_from_bytes(&bytes).unwrap().constant_name
        };
        assert_eq!(malformed(b"Test"), None);
        assert_eq!(malformed(b"Te\xFFt").as_deref(), Some("a?b"));
    }
}

#[test]
fn entries_that_name_each_other_are_refused_before_they_are_linked() {
    // Each pool with the first entry that names the wrong kind.
    let cycles: [(usize, &[&[u8]]); 4] = [
        // A method reference and its name and type, as the fuzzer found.
        (
            3,
            &[&[10, 0, 2, 0, 3], &[7, 0, 4], &[12, 0, 1, 0, 4], &[1, 0, 0]],
        ),
        // Two class entries.
        (1, &[&[7, 0, 2], &[7, 0, 1]]),
        // A method handle and a method type.
        (1, &[&[15, 5, 0, 2], &[16, 0, 1]]),
        // Each pass finds an earlier failure: class, dynamic, handle.
        (1, &[&[15, 5, 0, 2], &[17, 0, 0, 0, 3], &[7, 0, 1]]),
    ];
    for (entry, pool) in cycles {
        let bytes = pool_bytes(pool);
        let error = parse_class_from_bytes(&bytes).unwrap_err().to_string();
        assert!(
            error.contains(&format!(
                "entry {entry} refers to an entry of the wrong kind"
            )),
            "{error}"
        );
    }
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

/// `tests/fixtures/iface` holds javac 25's `--release 17` output for
/// ```java
/// public interface I {
///     default void m() {}
///     static void s() {}
///     private void p() {}
///     void a();
/// }
/// class Other {}
/// ```
/// compiled from `I.java`.
fn iface_fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/iface")
        .join(format!("{name}.class"));
    std::fs::read(&path).unwrap()
}

#[test]
fn only_a_non_abstract_non_static_non_private_interface_method_is_default() {
    let stub = parse_class_from_bytes(&iface_fixture("I")).unwrap();
    let is_default = |name: &str| {
        stub.members.iter().find_map(|m| match m.kind {
            MemberKind::Method { is_default, .. } if m.name == name => Some(is_default),
            _ => None,
        })
    };
    assert_eq!(is_default("m"), Some(true));
    assert_eq!(is_default("s"), Some(false));
    assert_eq!(is_default("p"), Some(false));
    assert_eq!(is_default("a"), Some(false));
}

#[test]
fn a_class_method_is_never_default() {
    let stub = parse_class_from_bytes(&class_bytes(61, 0x0021, 0x0001, None, &[])).unwrap();
    let method = stub.members.iter().find(|m| m.name == "test").unwrap();
    assert!(matches!(
        method.kind,
        MemberKind::Method {
            is_default: false,
            ..
        }
    ));
}

#[test]
fn source_file_is_read_from_the_attribute() {
    let stub = parse_class_from_bytes(&iface_fixture("Other")).unwrap();
    assert_eq!(stub.fqn.as_str(), "Other");
    assert_eq!(stub.source_file.as_deref(), Some("I.java"));
}

/// The fixtures in `tests/fixtures/nullability` are javac 25's output,
/// with `--release 17`, for these classes, compiled against local
/// declarations of the annotations they use. JSpecify `@Nullable` is a
/// `TYPE_USE` annotation, those on `Contested.both` but `@Nonnull` are
/// declaration annotations too, and the others are declaration
/// annotations alone:
///
/// ```java
/// @org.jspecify.annotations.NullMarked
/// public class Marked {
///     public @Nullable String find(String key, @Nullable Object fallback) { return null; }
/// }
/// @javax.annotation.ParametersAreNonnullByDefault
/// public class Defaulted {
///     @javax.annotation.CheckForNull public String name;
///     @org.jetbrains.annotations.NotNull public String get(String a, @CheckForNull String b) { return a; }
/// }
/// @NullMarked
/// @ParametersAreNonnullByDefault
/// public interface Contested {
///     @io.vertx.codegen.annotations.Nullable @org.jetbrains.annotations.NotNull
///     String both(@Nonnull(when = When.UNKNOWN) @Unmodifiable List<String> list, int plain);
/// }
/// ```
fn nullability_fixture(name: &str) -> ClassStub {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/nullability")
        .join(format!("{name}.class"));
    parse_class_from_bytes(&std::fs::read(&path).unwrap()).unwrap()
}

fn member<'a>(stub: &'a ClassStub, name: &str) -> &'a MemberStub {
    stub.members.iter().find(|m| m.name == name).unwrap()
}

/// `@NullMarked` makes the class's types non-null by default, and
/// JSpecify's type-use `@Nullable` marks a return type and a parameter.
#[test]
fn jspecify_annotations_set_nullability() {
    use vlie_binary_declarations::class_stub::{MemberNullability as N, Nullability};
    let stub = nullability_fixture("Marked");
    assert_eq!(stub.nullability_default, Nullability::NonNull);
    let find = member(&stub, "find");
    assert_eq!(find.nullability, N::Nullable);
    assert_eq!(find.param_nullability, vec![N::Unknown, N::Nullable]);
}

/// Declaration annotations mark fields, returns and parameters, and
/// `@ParametersAreNonnullByDefault` makes the unannotated parameters
/// non-null.
#[test]
fn declaration_annotations_and_parameter_defaults_set_nullability() {
    use vlie_binary_declarations::class_stub::{MemberNullability as N, Nullability};
    let stub = nullability_fixture("Defaulted");
    assert_eq!(stub.nullability_default, Nullability::Unknown);
    assert_eq!(member(&stub, "name").nullability, N::Nullable);
    let get = member(&stub, "get");
    assert_eq!(get.nullability, N::NonNull);
    assert_eq!(get.param_nullability, vec![N::NonNull, N::Nullable]);
    assert_eq!(
        get.jvm_descriptor,
        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"
    );
}

/// A stub keeps every annotation, because the options of the compilation
/// that reads the class decide which of them count.
#[test]
fn a_stub_keeps_every_annotation_of_a_type() {
    let stub = nullability_fixture("Contested");
    assert_eq!(
        stub.nullability_scope_annotations,
        [
            "org.jspecify.annotations.NullMarked",
            "javax.annotation.ParametersAreNonnullByDefault"
        ]
    );
    let names =
        |annotations: &[vlie_binary_declarations::class_stub::JavaTypeAnnotation]| -> Vec<_> {
            annotations
                .iter()
                .map(|a| (a.fqn.to_string(), a.when.as_deref().map(str::to_owned)))
                .collect()
        };
    let both = member(&stub, "both");
    assert_eq!(
        names(&both.type_annotations),
        [
            ("io.vertx.codegen.annotations.Nullable".to_owned(), None),
            ("org.jetbrains.annotations.NotNull".to_owned(), None),
        ]
    );
    let [list, plain] = both.param_type_annotations.as_slice() else {
        panic!("two parameters: {:?}", both.param_type_annotations);
    };
    assert_eq!(
        names(list),
        [
            (
                "javax.annotation.Nonnull".to_owned(),
                Some("UNKNOWN".to_owned())
            ),
            ("org.jetbrains.annotations.Unmodifiable".to_owned(), None),
        ]
    );
    assert!(plain.is_empty());
}

fn constructor_params(stub: &ClassStub) -> Vec<TypeRef> {
    let ctors: Vec<_> = stub
        .members
        .iter()
        .filter(|m| matches!(m.kind, MemberKind::Constructor { .. }))
        .collect();
    assert_eq!(ctors.len(), 1, "{ctors:?}");
    ctors[0].signature.param_types.clone()
}

/// A non-generic inner class constructor's descriptor, `(LOuter;I)V`,
/// loses its enclosing instance.
#[test]
fn an_inner_class_constructor_drops_its_enclosing_instance() {
    let stub = parse_class_from_bytes(&inner_fixture("Outer$Plain")).unwrap();
    assert!(stub.is_inner);
    assert_eq!(constructor_params(&stub), vec![TypeRef::simple("int")]);
}

/// `(LOuter;LOuter;)V` loses exactly one `Outer`: the second is the
/// declared parameter.
#[test]
fn an_inner_class_constructor_keeps_a_declared_outer_parameter() {
    let stub = parse_class_from_bytes(&inner_fixture("Outer$SelfTyped")).unwrap();
    assert_eq!(constructor_params(&stub), vec![TypeRef::simple("Outer")]);
}

/// A generic constructor's `Signature`, `(TT;)V`, already leaves the
/// enclosing instance out, so nothing more is dropped.
#[test]
fn a_generic_inner_class_constructor_keeps_its_signature_parameters() {
    let stub = parse_class_from_bytes(&inner_fixture("GenericOuter$Generic")).unwrap();
    let params = constructor_params(&stub);
    assert_eq!(params.len(), 1, "{params:?}");
    assert!(matches!(params[0], TypeRef::TypeVariable(_)), "{params:?}");
}

/// javac annotates only an inner class constructor's two source
/// parameters, so `key` is parameter 1 of the member.
#[test]
fn an_inner_class_constructor_keeps_its_requires_identity_parameter() {
    let stub = parse_class_from_bytes(&inner_fixture("Outer$Identity")).unwrap();
    let ctor = stub
        .members
        .iter()
        .position(|m| matches!(m.kind, MemberKind::Constructor { .. }))
        .unwrap() as u32;
    assert_eq!(stub.requires_identity.params, vec![(ctor, 1)]);
}

/// javac's `ClassReader.readMethod` rejects a method with a body in an
/// interface's class file older than 52.0.
#[test]
fn an_old_interface_with_a_method_body_is_unreadable() {
    let interface = 0x0601;
    let default = parse_class_from_bytes(&class_bytes(51, interface, 0x0001, None, &[]));
    assert_eq!(
        default
            .unwrap()
            .unreadable
            .as_ref()
            .map(|reason| reason.reason().as_str()),
        Some("default method found in version 51.0 classfile")
    );
    let static_method = parse_class_from_bytes(&class_bytes(51, interface, 0x0009, None, &[]));
    assert_eq!(
        static_method
            .unwrap()
            .unreadable
            .as_ref()
            .map(|reason| reason.reason().as_str()),
        Some("static method found in version 51.0 classfile")
    );
    let abstract_method = parse_class_from_bytes(&class_bytes(51, interface, 0x0401, None, &[]));
    assert_eq!(abstract_method.unwrap().unreadable, None);
    let java_8 = parse_class_from_bytes(&class_bytes(52, interface, 0x0001, None, &[]));
    assert_eq!(java_8.unwrap().unreadable, None);
}

/// REQ-8662: a class attribute no reader knows, here with a payload that
/// is no valid structure of any known attribute, is skipped, and the
/// class reads as it does without the attribute.
#[test]
fn an_unknown_class_attribute_is_skipped() {
    let plain = parse_class_from_bytes(&class_bytes(65, 0x0021, 0x0001, None, &[])).unwrap();
    for payload in [&[][..], &[0xFF; 3][..], &[0xCA, 0xFE, 0xBA, 0xBE, 0, 1][..]] {
        let bytes = class_bytes(
            65,
            0x0021,
            0x0001,
            Some(("com.example.VlieCustom", payload)),
            &[],
        );
        let stub = parse_class_from_bytes(&bytes)
            .unwrap_or_else(|e| panic!("an unknown attribute failed the class: {e}"));
        assert_eq!(stub, plain);
    }
}

/// A minimal class file named `internal_name` with one method `m` carrying
/// `method_flags` and `descriptor` and no attributes or annotations.
fn single_method_class_bytes(internal_name: &str, method_flags: u16, descriptor: &str) -> Vec<u8> {
    let utf8 = |s: &str| {
        let mut e = vec![1];
        e.extend((s.len() as u16).to_be_bytes());
        e.extend(s.as_bytes());
        e
    };
    let pool = [
        utf8(internal_name),
        vec![7, 0, 1],
        utf8("java/lang/Object"),
        vec![7, 0, 3],
        utf8("m"),
        utf8(descriptor),
    ];
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 69];
    out.extend((pool.len() as u16 + 1).to_be_bytes());
    for entry in &pool {
        out.extend(entry);
    }
    out.extend(0x0021u16.to_be_bytes()); // ACC_PUBLIC | ACC_SUPER
    out.extend([0, 2, 0, 4, 0, 0, 0, 0, 0, 1]);
    out.extend(method_flags.to_be_bytes());
    out.extend([0, 5, 0, 6, 0, 0, 0, 0]);
    out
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

/// kotlinc's own names, `$this$ext` for an extension receiver and
/// `<set-?>` for a default setter's value, are no parameter names.
#[test]
fn a_compiler_made_debug_name_is_no_parameter_name() {
    let stub = parse_class_from_bytes(&debug_class_bytes(
        0x0009,
        "m",
        "(Ljava/lang/String;I)V",
        &[("$this$ext", 0), ("count", 1)],
    ))
    .unwrap();
    assert_eq!(
        stub.members[0].signature.param_names.as_ref(),
        [None, Some(SmolStr::new("count"))]
    );
    let stub = parse_class_from_bytes(&debug_class_bytes(
        0x0001,
        "setX",
        "(I)V",
        &[("<set-?>", 1)],
    ))
    .unwrap();
    assert!(stub.members[0].signature.param_names.is_empty());
}

/// A class compiled with `-g` and without `-parameters` names its
/// parameters in the `LocalVariableTable`: the slots after `this`, a
/// `long` taking two, and a local that is not live from the first
/// instruction or sits in no parameter slot is no parameter.
#[test]
fn a_method_without_method_parameters_takes_its_debug_names() {
    let stub = parse_class_from_bytes(&debug_class_bytes(
        0x0001,
        "m",
        "(IJI)V",
        &[("count", 1), ("wide", 2), ("flag", 4), ("local", 5)],
    ))
    .unwrap();
    let names: Vec<_> = stub.members[0]
        .signature
        .param_names
        .iter()
        .map(|n| n.as_deref())
        .collect();
    assert_eq!(names, [Some("count"), Some("wide"), Some("flag")]);

    let stub =
        parse_class_from_bytes(&debug_class_bytes(0x0009, "m", "(I)V", &[("first", 0)])).unwrap();
    assert_eq!(
        stub.members[0].signature.param_names.as_ref(),
        [Some(SmolStr::new("first"))]
    );

    let stub = parse_class_from_bytes(&debug_class_bytes(0x0001, "m", "(I)V", &[])).unwrap();
    assert!(stub.members[0].signature.param_names.is_empty());
}

/// javac 25's `ClassReader` sets `SIGNATURE_POLYMORPHIC` via
/// `Types.isSignaturePolymorphic` — `native`, owner `MethodHandle` or
/// `VarHandle`, sole `Object[]` parameter — without checking annotations
/// or `ACC_VARARGS`.
#[test]
fn bytecode_polymorphic_signature_follows_javac_rule() {
    const PUBLIC_NATIVE: u16 = 0x0101;
    const PUBLIC_NATIVE_VARARGS: u16 = 0x0181;
    const PUBLIC_VARARGS: u16 = 0x0081;

    let cases = [
        (
            "java/lang/invoke/MethodHandle",
            PUBLIC_NATIVE_VARARGS,
            "([Ljava/lang/Object;)Ljava/lang/Object;",
            true,
        ),
        (
            "java/lang/invoke/VarHandle",
            PUBLIC_NATIVE,
            "([Ljava/lang/Object;)Ljava/lang/Object;",
            true,
        ),
        (
            "java/lang/invoke/MethodHandle",
            PUBLIC_VARARGS,
            "([Ljava/lang/Object;)Ljava/lang/Object;",
            false,
        ),
        (
            "java/lang/invoke/MethodHandle",
            PUBLIC_NATIVE_VARARGS,
            "([[Ljava/lang/Object;)Ljava/lang/Object;",
            false,
        ),
        (
            "java/lang/invoke/MethodHandle",
            PUBLIC_NATIVE_VARARGS,
            "([Ljava/lang/String;)Ljava/lang/Object;",
            false,
        ),
        (
            "java/lang/invoke/MethodHandle",
            PUBLIC_NATIVE_VARARGS,
            "([Ljava/lang/Object;I)Ljava/lang/Object;",
            false,
        ),
        (
            "java/lang/invoke/MethodHandle",
            PUBLIC_NATIVE_VARARGS,
            "([LObject;)Ljava/lang/Object;",
            false,
        ),
        (
            "java/lang/invoke/MethodHandle$Inner",
            PUBLIC_NATIVE_VARARGS,
            "([Ljava/lang/Object;)Ljava/lang/Object;",
            false,
        ),
        (
            "other/MethodHandle",
            PUBLIC_NATIVE_VARARGS,
            "([Ljava/lang/Object;)Ljava/lang/Object;",
            false,
        ),
    ];
    for (owner, flags, desc, expected) in cases {
        let stub = parse_class_from_bytes(&single_method_class_bytes(owner, flags, desc))
            .expect("synthetic class file must parse");
        assert_eq!(
            stub.members[0].polymorphic_signature, expected,
            "owner={owner} flags={flags:#x} desc={desc}"
        );
    }
}

#[test]
fn a_processors_supported_annotations_are_kept() {
    // Pool entries 8 on: the annotation types, `value`, the strings and
    // the enum constant.
    let extra = [
        "Ljavax/annotation/processing/SupportedAnnotationTypes;",
        "value",
        "*",
        "a.B",
        "Ljavax/annotation/processing/SupportedSourceVersion;",
        "Ljavax/lang/model/SourceVersion;",
        "RELEASE_6",
    ];
    let annotations = [
        0, 2, // two annotations
        0, 8, 0, 1, 0, 9, b'[', 0, 2, b's', 0, 10, b's', 0, 11, // types
        0, 12, 0, 1, 0, 9, b'e', 0, 13, 0, 14, // source version
    ];
    let stub = parse_class_from_bytes(&class_bytes(
        65,
        0x0021,
        0x0001,
        Some(("RuntimeVisibleAnnotations", &annotations)),
        &extra,
    ))
    .unwrap();
    let support = stub.processor_support;
    assert_eq!(support.source_version.as_deref(), Some("RELEASE_6"));
    assert_eq!(
        support.annotation_types,
        Some(vec![SmolStr::new("*"), SmolStr::new("a.B")])
    );
    assert_eq!(support.options, None);
}

/// Exercise descriptor conversion through a complete class read.
fn method_types(descriptor: &str) -> (Vec<TypeRef>, TypeRef) {
    let bytes = single_method_class_bytes("Test", 1, descriptor);
    let mut stub = parse_class_from_bytes(&bytes).unwrap();
    let signature = stub.members.pop().unwrap().signature;
    (signature.param_types, signature.return_type.unwrap())
}

#[test]
fn class_annotations_preserves_binary_dollar() {
    // Pool entries 8..=10: regular, nested, and literal-dollar annotations.
    let extra = ["Lp/Ann;", "Lp/Outer$NestedAnn;", "Lp/Ann$V1;"];
    let annotations = [
        0, 3, // three annotations, zero elements each
        0, 8, 0, 0, // Lp/Ann;
        0, 9, 0, 0, // Lp/Outer$NestedAnn;
        0, 10, 0, 0, // Lp/Ann$V1;
    ];
    let stub = parse_class_from_bytes(&class_bytes(
        65,
        0x0021,
        0x0001,
        Some(("RuntimeVisibleAnnotations", &annotations)),
        &extra,
    ))
    .unwrap();
    assert_eq!(
        stub.class_annotations,
        vec![
            SmolStr::new("p.Ann"),
            SmolStr::new("p.Outer$NestedAnn"),
            SmolStr::new("p.Ann$V1"),
        ]
    );
}

#[test]
fn descriptor_to_type_primitive() {
    let (params, result) = method_types("(IZ)V");
    assert_eq!(params, [TypeRef::simple("int"), TypeRef::simple("boolean")]);
    assert_eq!(result, TypeRef::simple("void"));
}

#[test]
fn descriptor_to_type_object() {
    assert_eq!(
        crate::display_name(&method_types("()Ljava/lang/String;").1),
        "java.lang.String"
    );
}

#[test]
fn descriptor_to_type_array() {
    let (params, result) = method_types("([I)[[Ljava/lang/String;");
    assert_eq!(crate::display_name(&params[0]), "int[]");
    assert_eq!(crate::display_name(&result), "java.lang.String[][]");
}

#[test]
fn parse_method_descriptor_simple() {
    let (params, return_type) = method_types("(II)V");
    assert_eq!(params.len(), 2);
    assert_eq!(crate::display_name(&return_type), "void");
}

#[test]
fn parse_param_types_keeps_the_parameter_following_a_class_descriptor() {
    // Regression test: the `L…;` arm read the class name with
    // `take_while(|c| *c != ';')` — which already consumes the `;` — and
    // then called `next()` again, swallowing the *next* parameter's
    // leading descriptor character. JUnit's
    // `assertEquals(Object, Object)` (`(Ljava/lang/Object;Ljava/lang/
    // Object;)V`) parsed as a one-parameter method, so every
    // `assertEquals(x, y)` on two reference arguments reported J11002.
    let (params, _) = method_types("(Ljava/lang/Object;Ljava/lang/Object;)V");
    let names: Vec<String> = params.iter().map(crate::display_name).collect();
    assert_eq!(names, ["java.lang.Object", "java.lang.Object"]);

    // The swallowed character was also mis-read as a parameter of its
    // own when it happened to be a primitive tag: `(Ljava/lang/Short;S)V`
    // lost the `short`, and `(Ljava/lang/Short;Ljava/lang/Short;)V`
    // reported `(Short, short)` — the `S` of `Short` in the second
    // parameter's own name.
    let (params, _) = method_types("(Ljava/lang/Short;S)V");
    let names: Vec<String> = params.iter().map(crate::display_name).collect();
    assert_eq!(names, ["java.lang.Short", "short"]);

    let (params, _) = method_types("(SLjava/lang/Short;Ljava/lang/String;)V");
    let names: Vec<String> = params.iter().map(crate::display_name).collect();
    assert_eq!(names, ["short", "java.lang.Short", "java.lang.String"]);
}

#[test]
fn parse_param_types_reads_an_object_array_parameter_without_its_l_tag() {
    // The `[` arm only *peeked* the `L` tag before reading the class
    // name, so the tag became part of the name (`Ljava.lang.String`),
    // and the trailing `next()` then ate the following parameter's
    // leading character.
    let (params, _) = method_types("([Ljava/lang/String;I)V");
    assert_eq!(params.len(), 2);
    match &params[0] {
        TypeRef::Array { inner, dims } => {
            assert_eq!(*dims, 1);
            assert_eq!(crate::display_name(inner), "java.lang.String");
        }
        other => panic!("expected TypeRef::Array, got {other:?}"),
    }
    assert_eq!(crate::display_name(&params[1]), "int");
}

#[test]
fn parse_method_descriptor_array_return_is_a_real_array_type_ref() {
    // Regression test: a method returning an array (`CtMethod[]
    // getMethods()`, descriptor `()[Ljavassist/CtMethod;`) used to
    // convert its return type via the string-based `descriptor_to_type`
    // (`TypeRef::simple("javassist.CtMethod[]")` — a single named type
    // with brackets baked into the *name*), not a real
    // `TypeRef::Array`. `resolve_type_id` could never resolve that bogus
    // name, so the receiver's whole type collapsed to `Error` and every
    // method called on it — starting with the synthetic
    // `iterator()`/`hasNext()`/`next()` a `for (T x : arr)` loop
    // desugars to — misreported as unresolved.
    let (_, return_type) = method_types("()[Ljavassist/CtMethod;");
    match return_type {
        TypeRef::Array { inner, dims } => {
            assert_eq!(dims, 1);
            assert_eq!(crate::display_name(&inner), "javassist.CtMethod");
        }
        other => panic!("expected TypeRef::Array, got {other:?}"),
    }
}

#[test]
fn parse_param_types_single() {
    let types = method_types("(I)V").0;
    assert_eq!(types.len(), 1);
}

#[test]
fn parse_param_types_multiple() {
    let types = method_types("(II)V").0;
    assert_eq!(types.len(), 2);
}

#[test]
fn class_stub_basic_fields() {
    let stub = ClassStub::new(SmolStr::from("java.lang.Object"));
    assert_eq!(stub.fqn.as_str(), "java.lang.Object");
    assert_eq!(stub.kind, ClassKind::Class);
}

#[test]
fn member_stub_method_default() {
    let stub = MemberStub {
        name: SmolStr::from("toString"),
        kind: MemberKind::Method {
            is_static: false,
            is_default: false,
            is_vararg: false,
        },
        visibility: Visibility::Public,
        modality: Modality::Open,
        signature: MemberSignature::default(),
        ..MemberStub::default()
    };
    match stub.kind {
        MemberKind::Method {
            is_static,
            is_default,
            ..
        } => {
            assert!(!is_static);
            assert!(!is_default);
        }
        _ => panic!("expected Method variant"),
    }
}

#[test]
fn probe_bifunction_type_params() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(_) = jdk.path() else {
        eprintln!("no jdk");
        return;
    };
    let src = vlie_binary_archives::JdkSource::JImage {
        path: jdk.path().unwrap().to_path_buf(),
    };
    // jimage internal path
    let bytes = vlie_binary_archives::read_jdk_class(
        &src,
        "/java.base/java/util/function/BiFunction.class",
    )
    .expect("read BiFunction");
    let stub = parse_class_from_bytes(&bytes).expect("parse");
    eprintln!(
        "BiFunction type_params = {:?}",
        stub.type_params
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>()
    );
    assert!(
        !stub.type_params.is_empty(),
        "BiFunction must have type params"
    );
}

/// A classpath enum's constants must come through as
/// `MemberKind::EnumConstant`, not as plain static fields.
///
/// `parse_field` never read `ACC_ENUM` (JVM Spec 4.5), so every bytecode
/// enum constant looked like an ordinary static field.
/// `type_declares_enum_constant` keys on the distinction, so a bare
/// `case NON_NULL:` label over a dependency's enum (JLS 14.11) resolved
/// against nothing and reported J06004 at every label — source enums,
/// which carry the distinction in the item tree, were unaffected, which
/// is why this only ever showed up on real classpaths.
#[test]
fn classpath_enum_constants_parse_as_enum_constants() {
    let jdk = vlie_binary_archives::detect_jdk();
    let Some(jdk_path) = jdk.path() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let src = vlie_binary_archives::JdkSource::JImage {
        path: jdk_path.to_path_buf(),
    };
    let bytes = vlie_binary_archives::read_jdk_class(
        &src,
        "/java.base/java/lang/annotation/RetentionPolicy.class",
    )
    .expect("read RetentionPolicy");
    let stub = parse_class_from_bytes(&bytes).expect("parse");
    let runtime = stub
        .members
        .iter()
        .find(|m| m.name.as_str() == "RUNTIME")
        .expect("RetentionPolicy declares RUNTIME");
    assert_eq!(
        runtime.kind,
        vlie_binary_declarations::class_stub::MemberKind::EnumConstant,
        "an ACC_ENUM field must parse as an enum constant, not a static field"
    );
    // `$VALUES`, the compiler-synthesized backing array, is a plain
    // static field and must stay one.
    if let Some(values) = stub.members.iter().find(|m| m.name.as_str() == "$VALUES") {
        assert!(
            matches!(
                values.kind,
                vlie_binary_declarations::class_stub::MemberKind::Field { .. }
            ),
            "a non-ACC_ENUM static field must stay a plain field"
        );
    }
}

/// Every method parsed from a classfile carries a return type, `void`
/// included. That is what lets a consumer read "no return type" on a
/// bytecode member as *unknown* rather than as `Unit`: the member is a
/// Kotlin `@Metadata` property that links no JVM getter or field.
#[test]
fn a_parsed_method_always_has_a_return_type_even_for_void() {
    let (params, ret) = method_types("(I)V");
    assert_eq!(params.len(), 1);
    assert_eq!(ret, TypeRef::simple("void"));
}

/// A class file with its own generic signature and the matching erased
/// superclass/interface entries.
fn signature_class(superclass: &str, interfaces: &[&str], signature: &str) -> ClassStub {
    let utf8 = |s: &str| {
        let mut entry = vec![1];
        entry.extend(u16::try_from(s.len()).unwrap().to_be_bytes());
        entry.extend(s.as_bytes());
        entry
    };
    let mut pool = vec![
        utf8("Test"),
        vec![7, 0, 1],
        utf8(superclass),
        vec![7, 0, 3],
        utf8("Signature"),
        utf8(signature),
    ];
    let mut interface_indices = Vec::new();
    for name in interfaces {
        let index = u16::try_from(pool.len() + 1).unwrap();
        let [hi, lo] = index.to_be_bytes();
        pool.push(utf8(name));
        pool.push(vec![7, hi, lo]);
        interface_indices.push(index + 1);
    }
    let entries: Vec<_> = pool.iter().map(Vec::as_slice).collect();
    let mut bytes = pool_bytes(&entries);
    // Replace the placeholder class header supplied by pool_bytes.
    let header = fixture_pool_end(&bytes);
    bytes.truncate(header);
    bytes.extend([0, 0x21, 0, 2, 0, 4]); // flags, this, super
    bytes.extend(
        u16::try_from(interface_indices.len())
            .unwrap()
            .to_be_bytes(),
    );
    for index in interface_indices {
        bytes.extend(index.to_be_bytes());
    }
    bytes.extend([0, 0, 0, 0, 0, 1, 0, 5, 0, 0, 0, 2, 0, 6]);
    parse_class_from_bytes(&bytes).unwrap()
}

/// The public reader's method signature when the class declares the given
/// erased descriptor and generic Signature attribute.
fn signature_method(descriptor: &str, signature: &str) -> MemberSignature {
    let mut bytes = class_bytes(61, 0x21, 1, None, &[descriptor, "Signature", signature]);
    let header = fixture_pool_end(&bytes);
    bytes.truncate(header + 12); // up to and including methods_count = 1
    bytes.extend([0, 1, 0, 5, 0, 8, 0, 1, 0, 9, 0, 0, 0, 2, 0, 10, 0, 0]);
    parse_class_from_bytes(&bytes)
        .unwrap()
        .members
        .remove(0)
        .signature
}

/// The public reader's field type from its erased descriptor and, if
/// present, its Signature attribute.
fn signature_field(descriptor: &str, signature: Option<&str>) -> TypeRef {
    let extras = [descriptor, "Signature", signature.unwrap_or("")];
    let mut bytes = class_bytes(61, 0x21, 1, None, &extras);
    let header = fixture_pool_end(&bytes);
    bytes.truncate(header + 8); // through interfaces_count = 0
    bytes.extend([0, 1, 0, 1, 0, 5, 0, 8]); // one field, public
    if signature.is_some() {
        bytes.extend([0, 1, 0, 9, 0, 0, 0, 2, 0, 10]);
    } else {
        bytes.extend([0, 0]);
    }
    bytes.extend([0, 0, 0, 0]); // methods and class attributes
    parse_class_from_bytes(&bytes)
        .unwrap()
        .members
        .remove(0)
        .signature
        .return_type
        .unwrap()
}

#[test]
fn parse_class_signature_with_type_variable_argument_preserves_it() {
    // Regression test: a class type signature's `<...>` type-argument
    // list used to be entirely skipped (only the erased base name was
    // kept) — `Ljava/lang/Class<TT;>;` (the parameter type of Mockito's
    // `<T> T mock(Class<T> classToMock)`, or `java.sql.Wrapper`'s
    // `<T> T unwrap(Class<T> iface)`) lost its own `T`, so nothing was
    // left to bind the call's actual type argument against, and the
    // resolved return type fell back to `Object`.
    let result = signature_field("Ljava/lang/Class;", Some("Ljava/lang/Class<TT;>;"));
    match result {
        TypeRef::Generic { base, args, .. } => {
            assert_eq!(base, "java.lang.Class");
            assert_eq!(args.len(), 1);
            assert!(matches!(&args[0], TypeArg::Type(t) if crate::display_name(t) == "T"));
        }
        other => panic!("expected TypeRef::Generic, got {other:?}"),
    }
}

#[test]
fn parse_class_signature_with_wildcard_argument() {
    let result = signature_field("Ljava/util/List;", Some("Ljava/util/List<*>;"));
    match result {
        TypeRef::Generic { args, .. } => {
            assert_eq!(args.len(), 1);
            assert!(matches!(&args[0], TypeArg::Wildcard { bound: None }));
        }
        other => panic!("expected TypeRef::Generic, got {other:?}"),
    }
}

#[test]
fn parse_class_signature_with_nested_class_type_argument() {
    // A nested class inside a generic signature's type argument
    // (`Collector$MetricFamilySamples`, io.prometheus.client's real
    // shape) keeps its binary `$` separator here — `stub_type_ref_to_def_type_ref`
    // (vlie-declaration-index) is responsible for splitting it into a proper nested
    // reference so it resolves to the same `TypeId` a dotted source
    // reference to the same class would.
    let result = signature_field(
        "Ljava/util/Enumeration;",
        Some("Ljava/util/Enumeration<Lio/prometheus/client/Collector$MetricFamilySamples;>;"),
    );
    match result {
        TypeRef::Generic { base, args, .. } => {
            assert_eq!(base, "java.util.Enumeration");
            assert_eq!(args.len(), 1);
            assert!(matches!(&args[0], TypeArg::Type(t)
                if crate::display_name(t) == "io.prometheus.client.Collector$MetricFamilySamples"));
        }
        other => panic!("expected TypeRef::Generic, got {other:?}"),
    }
}

/// An array parameter ends at its element type, so the next array
/// parameter's `[` is its own dimension, as in jakarta.validation's
/// `validateConstructorParameters(Constructor<? extends T>, Object[],
/// Class<?>...)`.
#[test]
fn parse_method_signature_with_consecutive_array_params() {
    let params = signature_method(
        "([Ljava/lang/Object;[Ljava/lang/Class;[[I)V",
        "([Ljava/lang/Object;[Ljava/lang/Class<*>;[[I)V",
    )
    .param_types;
    assert_eq!(params.len(), 3);
    assert_eq!(
        params[0],
        TypeRef::array(TypeRef::simple("java.lang.Object"), 1)
    );
    assert_eq!(
        params[1],
        TypeRef::array(
            TypeRef::inner(
                "java.lang.Class".to_string(),
                vec![TypeArg::Wildcard { bound: None }],
                None
            ),
            1
        )
    );
    assert_eq!(params[2], TypeRef::array(TypeRef::simple("int"), 2));
}

#[test]
fn parse_method_signature_with_bounded_type_param_and_type_variable_return() {
    // Regression test for two compounding bugs, both only ever exercised
    // by a *non-void*, bounded generic method signature (the only
    // previous test here used `(II)V`, an unbounded, void-returning
    // shape that happened to sidestep both):
    //
    // 1. The type-parameter name was read with `take_while(|c| *c !=
    //    ':')`, which also *consumes* the terminating `:` (the first
    //    element failing the predicate is still pulled from the
    //    iterator, just not yielded) — every bounded type parameter
    //    desynced the parser and the rest of the signature failed to
    //    parse (`InvalidSignature`), falling back to the erasure-only
    //    descriptor.
    // 2. The non-`void` return type branch advanced `chars` by one
    //    *before* calling `parse_type_signature`, eating the return
    //    type's own leading discriminant character (here `T`, from the
    //    type-variable reference `TT;`).
    //
    // This is exactly Mockito's `<T> T verify(T mock)`, whose signature
    // is `<T:Ljava/lang/Object;>(TT;)TT;`.
    let MemberSignature {
        type_params,
        param_types,
        return_type,
        ..
    } = signature_method(
        "(Ljava/lang/Object;)Ljava/lang/Object;",
        "<T:Ljava/lang/Object;>(TT;)TT;",
    );
    assert_eq!(type_params.len(), 1);
    assert_eq!(type_params[0].name, "T");
    assert_eq!(type_params[0].bounds.len(), 1);
    assert_eq!(
        crate::display_name(&type_params[0].bounds[0]),
        "java.lang.Object"
    );
    assert_eq!(param_types.len(), 1);
    assert_eq!(crate::display_name(&param_types[0]), "T");
    assert_eq!(
        return_type.as_ref().map(crate::display_name).as_deref(),
        Some("T")
    );
}

#[test]
fn parse_method_signature_with_two_bounded_type_params() {
    // Regression test: unlike `parse_class_signature`, whose type-param
    // loop only parses another bound when the next char is actually `:`
    // (see `parse_class_signature_multiple_type_params`, which already
    // covered this for class signatures), `parse_method_signature`'s own
    // (separately implemented) loop looped again unconditionally once
    // `chars.peek()` wasn't `>` or end — so after parsing the *first*
    // type parameter's one class bound, it tried to parse the *second*
    // type parameter's own name (`R`) as if it were another bound of the
    // first, which isn't a valid field-type-signature discriminant and
    // failed the whole method signature with `UnknownTypeChar('R')`. This
    // silently discarded every type-parameter, parameter, and
    // return-type detail for any bytecode generic method declaring two or
    // more of its own type parameters, falling back to the fully erased
    // descriptor — exactly `java.util.stream.Stream`'s `<A,R> R
    // collect(Collector<? super T,A,R> collector)`.
    let sig =
        "<A:Ljava/lang/Object;R:Ljava/lang/Object;>(Ljava/util/stream/Collector<-TT;TA;TR;>;)TR;";
    let MemberSignature {
        type_params,
        param_types,
        return_type,
        ..
    } = signature_method("(Ljava/util/stream/Collector;)Ljava/lang/Object;", sig);
    let names: Vec<&str> = type_params.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["A", "R"]);
    assert_eq!(param_types.len(), 1);
    match &param_types[0] {
        TypeRef::Generic { base, args, .. } => {
            assert_eq!(base, "java.util.stream.Collector");
            assert_eq!(args.len(), 3);
            assert!(matches!(&args[0], TypeArg::SuperWildcard { bound: t }
                if crate::display_name(t) == "T"));
            assert!(matches!(&args[1], TypeArg::Type(t) if crate::display_name(t) == "A"));
            assert!(matches!(&args[2], TypeArg::Type(t) if crate::display_name(t) == "R"));
        }
        other => panic!("expected TypeRef::Generic, got {other:?}"),
    }
    assert_eq!(
        return_type.as_ref().map(crate::display_name).as_deref(),
        Some("R")
    );
}

#[test]
fn parse_class_signature_multiple_type_params() {
    // `java.util.function.BiFunction<T,U,R>` — three type parameters, each
    // with a `java.lang.Object` class bound. A previous parser consumed the
    // `:` name/bound separator with `take_while`, desyncing the stream so it
    // returned `Err` (and every generic classpath type looked non-generic,
    // wrongly triggering J09005 `TypeDoesNotTakeParameters`).
    let sig = "<T:Ljava/lang/Object;U:Ljava/lang/Object;R:Ljava/lang/Object;>Ljava/lang/Object;";
    let ClassStub {
        type_params,
        superclass,
        ..
    } = signature_class("java/lang/Object", &[], sig);
    let names: Vec<&str> = type_params.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["T", "U", "R"]);
    assert!(superclass.is_some());
}

#[test]
fn parse_class_signature_bounded_and_interface_bounds() {
    // `<T:LFoo;:LBar;>` — a class bound plus an interface bound on one param.
    let ClassStub { type_params, .. } =
        signature_class("java/lang/Object", &[], "<T:LFoo;:LBar;>Ljava/lang/Object;");
    assert_eq!(type_params.len(), 1);
    assert_eq!(type_params[0].name.as_str(), "T");
    assert_eq!(type_params[0].bounds.len(), 2);
}

#[test]
fn parse_class_signature_with_generic_interface() {
    // `java.util.List<E>` — its superinterface `Collection<E>` carries a type
    // argument whose `;` must not terminate the enclosing class name early.
    let sig = "<E:Ljava/lang/Object;>Ljava/lang/Object;Ljava/util/Collection<TE;>;";
    let ClassStub {
        type_params,
        interfaces,
        ..
    } = signature_class("java/lang/Object", &["java/util/Collection"], sig);
    assert_eq!(
        type_params
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        ["E"]
    );
    assert_eq!(interfaces.len(), 1);
    // The type argument (`E`, the class's own type variable) is preserved,
    // not discarded — see `parse_type_signature`'s `TypeRef::Generic` case.
    assert_eq!(
        crate::display_name(&interfaces[0]),
        "java.util.Collection<E>"
    );
}

/// Regression test: the F-bounded builder-pattern shape (Prometheus's
/// `Summary$Builder extends SimpleCollector$Builder<Summary$Builder,
/// Summary>` — a subclass with *no* type parameters of its own,
/// supplying concrete/self-referencing type arguments to its generic
/// superclass) must preserve the superclass's own type arguments, not
/// just its erased base name. Without this, every inherited fluent
/// builder method's return type substituted to nothing and poisoned the
/// whole call chain.
#[test]
fn parse_class_signature_with_f_bounded_builder_superclass() {
    let sig = "Lio/prometheus/client/SimpleCollector$Builder<Lio/prometheus/client/Summary$Builder;Lio/prometheus/client/Summary;>;";
    let ClassStub {
        type_params,
        superclass,
        ..
    } = signature_class("io/prometheus/client/SimpleCollector$Builder", &[], sig);
    assert!(type_params.is_empty());
    let superclass = superclass.expect("must have a superclass");
    assert_eq!(
        crate::display_name(&superclass),
        "io.prometheus.client.SimpleCollector$Builder<io.prometheus.client.Summary$Builder, io.prometheus.client.Summary>"
    );
}

#[test]
fn parse_field_signature_returns_type_ref() {
    let result = signature_field(
        "Ljava/util/List;",
        Some("Ljava/util/List<Ljava/lang/String;>;"),
    );
    assert_eq!(
        crate::display_name(&result),
        "java.util.List<java.lang.String>"
    );
}

#[test]
fn parse_field_array_type_is_a_real_array_type_ref() {
    let field_type = signature_field("[I", None);
    match field_type {
        TypeRef::Array { inner, dims } => {
            assert_eq!(dims, 1);
            assert_eq!(crate::display_name(&inner), "int");
        }
        other => panic!("expected TypeRef::Array, got {other:?}"),
    }
}
