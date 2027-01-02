// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a stub keeps of the annotations of a class file without Kotlin
//! metadata.
//!
//! The fixtures in `tests/fixtures/java-annotations` are javac 27's output,
//! with `--release 17 -g:none`, for this class. Its annotation `A` has the
//! default retention, which keeps a use from reflection.
//!
//! ```java
//! @A(text = "t", flag = true, level = Level.LOW, type = String.class, count = 1)
//! @Deprecated
//! public abstract class Annotated implements Comparable<Annotated> {
//!     @A(text = "field") public int field;
//!     public int bare;
//!     public Annotated() {}
//!     @A public Annotated(int size) {}
//!     @A(level = Level.HIGH) @Deprecated public abstract void method();
//!     public abstract void method(int size);
//!     @A(text = "compared") public int compareTo(Annotated other) { return 0; }
//!     public class Inner {
//!         @A(flag = false) public Inner(String name) {}
//!     }
//! }
//! ```

use smol_str::SmolStr;
use vlie_binary_declarations::kotlin_model::{KotlinAnnotation, KotlinAnnotationValue as Value};
use vlie_binary_declarations::{ClassStub, MemberStub};
use vlie_class_file::parse_class_from_bytes;

const ANNOTATED: &[u8] = include_bytes!("../fixtures/java-annotations/Annotated.class");
const INNER: &[u8] = include_bytes!("../fixtures/java-annotations/Annotated$Inner.class");

fn annotation<const N: usize>(class: &str, arguments: [(&str, Value); N]) -> KotlinAnnotation {
    KotlinAnnotation {
        class: SmolStr::new(class),
        arguments: arguments
            .map(|(name, value)| (SmolStr::new(name), value))
            .to_vec(),
    }
}

fn level(entry: &str) -> Value {
    Value::Enum {
        class: "lib.Level".into(),
        entry: entry.into(),
    }
}

fn member<'a>(stub: &'a ClassStub, name: &str, descriptor: &str) -> &'a MemberStub {
    stub.members
        .iter()
        .find(|member| member.name == name && member.jvm_descriptor == descriptor)
        .unwrap_or_else(|| panic!("{name}{descriptor} is a member"))
}

#[test]
fn a_java_class_keeps_the_arguments_of_its_annotations() {
    let stub = parse_class_from_bytes(ANNOTATED).expect("a class file of javac");
    let [deprecated, own] = &stub.java_annotations[..] else {
        panic!("two annotations: {:?}", stub.java_annotations);
    };
    assert_eq!(*deprecated, annotation("java.lang.Deprecated", []));
    assert_eq!(own.class, "lib.A");
    for argument in [
        ("text", Value::String("t".into())),
        ("flag", Value::Boolean(true)),
        ("level", level("LOW")),
    ] {
        let argument = (SmolStr::new(argument.0), argument.1);
        assert!(own.arguments.contains(&argument), "{argument:?}: {own:?}");
    }
}

/// An overload is told from another by its descriptor, and the annotation
/// of an implementation stays off the bridge javac writes beside it.
#[test]
fn a_java_member_keeps_its_own_annotations() {
    let stub = parse_class_from_bytes(ANNOTATED).expect("a class file of javac");
    let own = |arguments| annotation("lib.A", arguments);
    for (name, descriptor, expected) in [
        (
            "field",
            "I",
            vec![annotation(
                "lib.A",
                [("text", Value::String("field".into()))],
            )],
        ),
        ("bare", "I", vec![]),
        ("<init>", "()V", vec![]),
        ("<init>", "(I)V", vec![annotation("lib.A", [])]),
        (
            "method",
            "()V",
            vec![
                annotation("java.lang.Deprecated", []),
                own([("level", level("HIGH"))]),
            ],
        ),
        ("method", "(I)V", vec![]),
        (
            "compareTo",
            "(Llib/Annotated;)I",
            vec![own([("text", Value::String("compared".into()))])],
        ),
    ] {
        let found = &member(&stub, name, descriptor).java_annotations;
        assert_eq!(*found, expected, "{name}{descriptor}");
    }
}

/// The descriptor of an inner class's constructor takes the enclosing
/// instance, which the stub's parameters leave out.
#[test]
fn the_constructor_of_an_inner_java_class_keeps_its_annotations() {
    let stub = parse_class_from_bytes(INNER).expect("a class file of javac");
    let constructor = member(&stub, "<init>", "(Llib/Annotated;Ljava/lang/String;)V");
    assert_eq!(constructor.signature.param_types.len(), 1);
    assert_eq!(
        constructor.java_annotations,
        [annotation("lib.A", [("flag", Value::Boolean(false))])]
    );
}
