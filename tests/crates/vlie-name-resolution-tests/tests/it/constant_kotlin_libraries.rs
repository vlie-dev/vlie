// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a compiled Kotlin library gives a constant: its own constants, and
//! declarations an import alias puts under the name of an intrinsic, which
//! take a call only where their compiled signature does.

use vlie_core::KotlinVersion;
use vlie_type_model::constant::Constant as C;

use crate::constant_probe::{add_library, character, const_val, kotlin_db, string, uint};

/// The types the signatures of the library name.
const COLLECTIONS: &str = "package kotlin.collections
interface Iterable<T>
interface List<T> : Iterable<T>
";

/// The value of `const val X` in a file that imports `import`.
fn value(import: &str, declaration: &str) -> Option<C> {
    let text = format!("import {import}\nconst val X{declaration}\n");
    let (mut db, file) = kotlin_db(&[COLLECTIONS, &text], &[], KotlinVersion::V2_5, &[]);
    add_library(
        &mut db,
        &["kotlin-callables.jar", "kotlin-multifile-assertions.jar"],
    );
    const_val(db.db(), file, "X")
}

#[test]
fn a_library_constant_is_read_by_its_simple_and_its_qualified_name() {
    for (import, declaration, expected) in [
        (
            "lib.multifile.SIGNED_CONST",
            " = SIGNED_CONST",
            Some(C::Int(42)),
        ),
        (
            "lib.multifile.SIGNED_CONST as S",
            " = S + 1",
            Some(C::Int(43)),
        ),
        ("lib.multifile.*", " = SIGNED_CONST", Some(C::Int(42))),
        (
            "lib.multifile.UNSIGNED_CONST",
            " = UNSIGNED_CONST",
            Some(uint(0x8000_0001)),
        ),
        (
            "lib.calls.*",
            " = lib.multifile.SIGNED_CONST",
            Some(C::Int(42)),
        ),
        (
            "lib.calls.*",
            " = lib.multifile.UNSIGNED_CONST",
            Some(uint(0x8000_0001)),
        ),
        ("lib.calls.*", " = SIGNED_CONST", None),
        ("lib.multifile.*", " = plainVal", None),
        ("lib.calls.*", " = lib.multifile.plainVal", None),
        ("lib.calls.*", " = lib.multifile.missing", None),
    ] {
        assert_eq!(
            value(import, declaration),
            expected,
            "{import}: {declaration}"
        );
    }
}

/// An extension whose receiver `String` is or inherits from takes the call
/// of `uppercase`. One that needs an argument, a function without a receiver
/// and a property of a type that can't be called don't.
#[test]
fn a_library_extension_takes_what_its_signature_allows() {
    let upper = || Some(string("A"));
    for (name, expected) in [
        ("shout", None),
        ("orDash", None),
        ("describe", None),
        ("head", upper()),
        ("second", upper()),
        ("clampTo", upper()),
        ("also2", upper()),
        ("total", upper()),
        ("twice", upper()),
        ("open", upper()),
        ("launch", upper()),
        ("version", upper()),
    ] {
        let import = format!("lib.calls.{name} as uppercase");
        assert_eq!(value(&import, " = \"a\".uppercase()"), expected, "{name}");
    }
    for (name, expected) in [
        ("clampTo", None),
        ("also2", Some(C::Int(3))),
        ("describe", Some(C::Int(3))),
    ] {
        let import = format!("lib.calls.{name} as floorDiv");
        assert_eq!(value(&import, " = 7.floorDiv(2)"), expected, "{name}");
    }
}

/// A function or a constructor that takes one `Int`, whatever it defaults or
/// takes any value for, takes the call of `Char`.
#[test]
fn a_library_function_or_constructor_takes_the_call_of_char() {
    let a = || Some(character('A'));
    for (name, expected) in [
        ("calls.launch", None),
        ("calls.Box", None),
        ("multifile.assertNull", None),
        ("multifile.describe", None),
        ("calls.version", a()),
        ("calls.shout", a()),
        ("calls.Box.Lid", a()),
        ("multifile.assertEquals", a()),
        ("multifile.pick", a()),
        ("multifile.SIGNED_CONST", a()),
        ("multifile.plainVal", a()),
    ] {
        let import = format!("lib.{name} as Char");
        assert_eq!(value(&import, " = Char(65)"), expected, "{name}");
    }
}
