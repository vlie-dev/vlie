// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The JDK method tables of the theme 54 rules, one table per role a method
//! plays in a rewrite.

use super::super::jdk_methods::{Availability, JdkMethod, Receiver};

/// One JDK method, matched exactly: no override in a subtype stands for it.
macro_rules! exact {
    ($owner:literal, $name:expr, [$($param:expr),*]) => {
        exact!($owner, $name, [$($param),*], Availability::ALWAYS)
    };
    ($owner:literal, $name:expr, [$($param:expr),*], $since:expr) => {
        JdkMethod {
            owner: $owner,
            name: $name,
            params: &[$($param),*],
            since: $since,
            receiver: Receiver::Exact,
        }
    };
}

/// The constructor name a table entry for a constructor carries.
pub(super) const INIT: &str = vlie_item_tree::CONSTRUCTOR_NAME;

/// A primitive wrapper class and the members the rules build on.
pub(super) struct Wrapper {
    /// The binary name, `java.lang.Integer`.
    pub(super) binary: &'static str,
    /// The simple name, `Integer`.
    pub(super) simple: &'static str,
    /// The static method that parses a string to the primitive, when the
    /// class has one.
    pub(super) parse: Option<&'static str>,
}

pub(super) const WRAPPERS: [Wrapper; 8] = [
    Wrapper {
        binary: "java.lang.Boolean",
        simple: "Boolean",
        parse: Some("parseBoolean"),
    },
    Wrapper {
        binary: "java.lang.Byte",
        simple: "Byte",
        parse: Some("parseByte"),
    },
    Wrapper {
        binary: "java.lang.Character",
        simple: "Character",
        parse: None,
    },
    Wrapper {
        binary: "java.lang.Short",
        simple: "Short",
        parse: Some("parseShort"),
    },
    Wrapper {
        binary: "java.lang.Integer",
        simple: "Integer",
        parse: Some("parseInt"),
    },
    Wrapper {
        binary: "java.lang.Long",
        simple: "Long",
        parse: Some("parseLong"),
    },
    Wrapper {
        binary: "java.lang.Float",
        simple: "Float",
        parse: Some("parseFloat"),
    },
    Wrapper {
        binary: "java.lang.Double",
        simple: "Double",
        parse: Some("parseDouble"),
    },
];

/// The wrapper class whose binary name is `binary`.
pub(super) fn wrapper(binary: &str) -> Option<&'static Wrapper> {
    WRAPPERS.iter().find(|w| w.binary == binary)
}

pub(super) const STRING: &str = "java.lang.String";

/// The factories that build a wrapper from a string: `valueOf(String)`,
/// `valueOf(String, int)` where the class also has a `parse` with a radix,
/// and the `String` constructor.
pub(super) const STRING_FACTORIES: &[JdkMethod] = &[
    exact!("java.lang.Boolean", "valueOf", [STRING]),
    exact!("java.lang.Byte", "valueOf", [STRING]),
    exact!("java.lang.Short", "valueOf", [STRING]),
    exact!("java.lang.Integer", "valueOf", [STRING]),
    exact!("java.lang.Long", "valueOf", [STRING]),
    exact!("java.lang.Float", "valueOf", [STRING]),
    exact!("java.lang.Double", "valueOf", [STRING]),
    exact!("java.lang.Byte", "valueOf", [STRING, "int"]),
    exact!("java.lang.Short", "valueOf", [STRING, "int"]),
    exact!("java.lang.Integer", "valueOf", [STRING, "int"]),
    exact!("java.lang.Long", "valueOf", [STRING, "int"]),
    exact!("java.lang.Boolean", INIT, [STRING]),
    exact!("java.lang.Byte", INIT, [STRING]),
    exact!("java.lang.Short", INIT, [STRING]),
    exact!("java.lang.Integer", INIT, [STRING]),
    exact!("java.lang.Long", INIT, [STRING]),
    exact!("java.lang.Float", INIT, [STRING]),
    exact!("java.lang.Double", INIT, [STRING]),
];

/// The methods that unbox a wrapper to its own primitive.
pub(super) const UNBOXING: &[JdkMethod] = &[
    exact!("java.lang.Boolean", "booleanValue", []),
    exact!("java.lang.Byte", "byteValue", []),
    exact!("java.lang.Short", "shortValue", []),
    exact!("java.lang.Integer", "intValue", []),
    exact!("java.lang.Long", "longValue", []),
    exact!("java.lang.Float", "floatValue", []),
    exact!("java.lang.Double", "doubleValue", []),
];

/// The factories that box a primitive: `valueOf(prim)` and the constructor.
pub(super) const PRIMITIVE_FACTORIES: &[JdkMethod] = &[
    exact!("java.lang.Boolean", "valueOf", ["boolean"]),
    exact!("java.lang.Byte", "valueOf", ["byte"]),
    exact!("java.lang.Character", "valueOf", ["char"]),
    exact!("java.lang.Short", "valueOf", ["short"]),
    exact!("java.lang.Integer", "valueOf", ["int"]),
    exact!("java.lang.Long", "valueOf", ["long"]),
    exact!("java.lang.Float", "valueOf", ["float"]),
    exact!("java.lang.Double", "valueOf", ["double"]),
    exact!("java.lang.Boolean", INIT, ["boolean"]),
    exact!("java.lang.Byte", INIT, ["byte"]),
    exact!("java.lang.Character", INIT, ["char"]),
    exact!("java.lang.Short", INIT, ["short"]),
    exact!("java.lang.Integer", INIT, ["int"]),
    exact!("java.lang.Long", INIT, ["long"]),
    exact!("java.lang.Float", INIT, ["float"]),
    exact!("java.lang.Double", INIT, ["double"]),
];

/// A wrapper's own `toString()`.
pub(super) const BOXED_TO_STRING: &[JdkMethod] = &[
    exact!("java.lang.Boolean", "toString", []),
    exact!("java.lang.Byte", "toString", []),
    exact!("java.lang.Character", "toString", []),
    exact!("java.lang.Short", "toString", []),
    exact!("java.lang.Integer", "toString", []),
    exact!("java.lang.Long", "toString", []),
    exact!("java.lang.Float", "toString", []),
    exact!("java.lang.Double", "toString", []),
];

/// A wrapper's own `compareTo`, gated by the release that added the static
/// `compare` the fix calls.
pub(super) const BOXED_COMPARE_TO: &[JdkMethod] = &[
    exact!(
        "java.lang.Boolean",
        "compareTo",
        ["java.lang.Boolean"],
        Availability::java(7)
    ),
    exact!(
        "java.lang.Byte",
        "compareTo",
        ["java.lang.Byte"],
        Availability::java(7)
    ),
    exact!(
        "java.lang.Character",
        "compareTo",
        ["java.lang.Character"],
        Availability::java(7)
    ),
    exact!(
        "java.lang.Short",
        "compareTo",
        ["java.lang.Short"],
        Availability::java(7)
    ),
    exact!(
        "java.lang.Integer",
        "compareTo",
        ["java.lang.Integer"],
        Availability::java(7)
    ),
    exact!(
        "java.lang.Long",
        "compareTo",
        ["java.lang.Long"],
        Availability::java(7)
    ),
    exact!("java.lang.Float", "compareTo", ["java.lang.Float"]),
    exact!("java.lang.Double", "compareTo", ["java.lang.Double"]),
];

/// `java.util.Objects.hash(Object...)`.
pub(super) const OBJECTS_HASH: &[JdkMethod] =
    &[exact!("java.util.Objects", "hash", ["java.lang.Object[]"])];

/// `java.util.Objects.hashCode(Object)`.
pub(super) const OBJECTS_HASH_CODE: &[JdkMethod] = &[exact!(
    "java.util.Objects",
    "hashCode",
    ["java.lang.Object"]
)];

/// `Object.hashCode()` and every override of it.
pub(super) const OBJECT_HASH_CODE: &[JdkMethod] = &[JdkMethod {
    owner: "java.lang.Object",
    name: "hashCode",
    params: &[],
    since: Availability::ALWAYS,
    receiver: Receiver::AnySubtype,
}];

/// A wrapper's static `hashCode(primitive)`.
pub(super) const WRAPPER_HASH_CODE: &[JdkMethod] = &[
    exact!(
        "java.lang.Boolean",
        "hashCode",
        ["boolean"],
        Availability::java(8)
    ),
    exact!(
        "java.lang.Byte",
        "hashCode",
        ["byte"],
        Availability::java(8)
    ),
    exact!(
        "java.lang.Character",
        "hashCode",
        ["char"],
        Availability::java(8)
    ),
    exact!(
        "java.lang.Short",
        "hashCode",
        ["short"],
        Availability::java(8)
    ),
    exact!(
        "java.lang.Integer",
        "hashCode",
        ["int"],
        Availability::java(8)
    ),
    exact!(
        "java.lang.Long",
        "hashCode",
        ["long"],
        Availability::java(8)
    ),
    exact!(
        "java.lang.Float",
        "hashCode",
        ["float"],
        Availability::java(8)
    ),
    exact!(
        "java.lang.Double",
        "hashCode",
        ["double"],
        Availability::java(8)
    ),
];

/// The `java.util.Date` comparisons, each matched on `Date` itself: a
/// subclass may override them with another meaning.
pub(super) const DATE: &str = "java.util.Date";

pub(super) const DATE_COMPARISONS: &[JdkMethod] = &[
    exact!("java.util.Date", "before", ["java.util.Date"]),
    exact!("java.util.Date", "after", ["java.util.Date"]),
    exact!("java.util.Date", "equals", ["java.lang.Object"]),
];

/// The release that added `Long.hashCode(long)`.
pub(super) const LONG_HASH_CODE_SINCE: Availability = Availability::java(8);
