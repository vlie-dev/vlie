// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The method names a language construct calls by convention: Kotlin's
//! operator conventions and delegated-property accessors, and the iteration
//! protocol both languages' `for` loops desugar to. One table spells each
//! name once, so a check asks `ConventionName::from_name(name)` and never
//! compares the literal of its own. `componentN` is a name pattern, not one
//! name, and has no entry.

macro_rules! convention_names {
    ( $( $(#[$vmeta:meta])* $variant:ident = $name:literal, )+ ) => {
        /// A method name a language construct calls by convention.
        #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
        pub enum ConventionName {
            $( $(#[$vmeta])* $variant, )+
        }

        impl ConventionName {
            /// Every convention name, in declaration order.
            pub const ALL: &'static [ConventionName] = &[$(ConventionName::$variant),+];

            /// The method name as source and class files spell it.
            pub fn as_str(self) -> &'static str {
                match self {
                    $( ConventionName::$variant => $name, )+
                }
            }

            /// The convention `name` spells, or `None` when it spells none.
            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $( $name => Some(ConventionName::$variant), )+
                    _ => None,
                }
            }
        }
    };
}

convention_names! {
    /// `unaryPlus`, prefix `+a`.
    UnaryPlus = "unaryPlus",
    /// `unaryMinus`, prefix `-a`.
    UnaryMinus = "unaryMinus",
    /// `not`, prefix `!a`.
    Not = "not",
    /// `inc`, `a++` and `++a`.
    Inc = "inc",
    /// `dec`, `a--` and `--a`.
    Dec = "dec",
    /// `plus`, `a + b`.
    Plus = "plus",
    /// `minus`, `a - b`.
    Minus = "minus",
    /// `times`, `a * b`.
    Times = "times",
    /// `div`, `a / b`.
    Div = "div",
    /// `rem`, `a % b`.
    Rem = "rem",
    /// `mod`, the legacy name of `rem`.
    Mod = "mod",
    /// `rangeTo`, `a..b`.
    RangeTo = "rangeTo",
    /// `rangeUntil`, `a..<b`.
    RangeUntil = "rangeUntil",
    /// `contains`, `a in b`.
    Contains = "contains",
    /// `compareTo`, `a < b` and the other comparisons.
    CompareTo = "compareTo",
    /// `plusAssign`, `a += b`.
    PlusAssign = "plusAssign",
    /// `minusAssign`, `a -= b`.
    MinusAssign = "minusAssign",
    /// `timesAssign`, `a *= b`.
    TimesAssign = "timesAssign",
    /// `divAssign`, `a /= b`.
    DivAssign = "divAssign",
    /// `remAssign`, `a %= b`.
    RemAssign = "remAssign",
    /// `modAssign`, the legacy name of `remAssign`.
    ModAssign = "modAssign",
    /// `get`, `a[i]`.
    Get = "get",
    /// `set`, `a[i] = b`.
    Set = "set",
    /// `invoke`, `a(b)` on a value.
    Invoke = "invoke",
    /// `iterator`, the source of a `for` loop.
    Iterator = "iterator",
    /// `hasNext`, a `for` loop's test.
    HasNext = "hasNext",
    /// `next`, a `for` loop's step.
    Next = "next",
    /// `getValue`, a delegated property's read.
    GetValue = "getValue",
    /// `setValue`, a delegated property's write.
    SetValue = "setValue",
    /// `provideDelegate`, a delegate's creation.
    ProvideDelegate = "provideDelegate",
}

/// Whether `name` is a `componentN` that a destructuring declaration calls.
/// These names follow a pattern, so [`ConventionName`] holds none of them.
pub fn is_component_name(name: &str) -> bool {
    name.strip_prefix("component")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_convention_name_reads_back_as_itself() {
        for &convention in ConventionName::ALL {
            assert_eq!(
                ConventionName::from_name(convention.as_str()),
                Some(convention)
            );
        }
        assert_eq!(ConventionName::from_name("component1"), None);
        assert_eq!(ConventionName::from_name("Plus"), None);
    }
}
