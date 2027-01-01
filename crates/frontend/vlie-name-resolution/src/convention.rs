// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The method names a language construct calls by convention: Kotlin's
//! operator conventions and delegated-property accessors, and the iteration
//! protocol both languages' `for` loops desugar to. One table spells each
//! name once, so a check asks `ConventionName::from_name(name)` and never
//! compares the literal of its own. `componentN` is a name pattern, not one
//! name, and has no entry.

use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_syntax_kind::SyntaxKind;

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

/// The functions a Kotlin operator token of `kind` can call by convention,
/// whatever its operands; none for a token that is no such operator.
pub fn operator_functions(kind: SyntaxKind) -> &'static [ConventionName] {
    use ConventionName as C;
    match kind {
        SyntaxKind::PLUS => &[C::Plus, C::UnaryPlus],
        SyntaxKind::MINUS => &[C::Minus, C::UnaryMinus],
        SyntaxKind::STAR => &[C::Times],
        SyntaxKind::SLASH => &[C::Div],
        SyntaxKind::PERCENT => &[C::Rem, C::Mod],
        SyntaxKind::BANG => &[C::Not],
        SyntaxKind::PLUS_PLUS => &[C::Inc],
        SyntaxKind::MINUS_MINUS => &[C::Dec],
        SyntaxKind::RANGE => &[C::RangeTo],
        SyntaxKind::RANGE_UNTIL => &[C::RangeUntil],
        SyntaxKind::KT_IN_KW => &[C::Contains],
        SyntaxKind::LT | SyntaxKind::GT | SyntaxKind::LT_EQ | SyntaxKind::GT_EQ => &[C::CompareTo],
        SyntaxKind::L_BRACKET => &[C::Get, C::Set],
        SyntaxKind::PLUS_EQ => &[C::PlusAssign, C::Plus],
        SyntaxKind::MINUS_EQ => &[C::MinusAssign, C::Minus],
        SyntaxKind::STAR_EQ => &[C::TimesAssign, C::Times],
        SyntaxKind::SLASH_EQ => &[C::DivAssign, C::Div],
        SyntaxKind::PERCENT_EQ => &[C::RemAssign, C::ModAssign, C::Rem, C::Mod],
        _ => &[],
    }
}

/// The tokens of the Kotlin operator expression `node` that can call a
/// function by convention; none for any other node, a type argument list's
/// `<` or a collection literal's `[` included.
pub fn operator_tokens(node: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> {
    let is_operator = matches!(
        node.kind(),
        SyntaxKind::KT_BINARY_EXPR
            | SyntaxKind::KT_IN_EXPR
            | SyntaxKind::KT_RANGE_EXPR
            | SyntaxKind::KT_UNARY_EXPR
            | SyntaxKind::KT_POSTFIX_EXPR
            | SyntaxKind::KT_INDEX_EXPR
            | SyntaxKind::KT_WHEN_CONDITION
            | SyntaxKind::KT_ASSIGNMENT_STMT
    );
    is_operator
        .then(|| node.children_with_tokens())
        .into_iter()
        .flatten()
        .filter_map(|element| element.into_token())
        .filter(|token| !operator_functions(token.kind()).is_empty())
}

/// Whether `name` is a `componentN` that a destructuring declaration calls.
/// These names follow a pattern, so [`ConventionName`] holds none of them.
pub fn is_component_name(name: &str) -> bool {
    name.strip_prefix("component").is_some_and(|rest| {
        !rest.is_empty() && !rest.starts_with('0') && rest.bytes().all(|b| b.is_ascii_digit())
    })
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

    #[test]
    fn is_component_name_rejects_zero_and_leading_zeros() {
        assert!(is_component_name("component1"));
        assert!(is_component_name("component2"));
        assert!(is_component_name("component10"));
        assert!(!is_component_name("component0"));
        assert!(!is_component_name("component01"));
        assert!(!is_component_name("component00"));
        assert!(!is_component_name("component"));
        assert!(!is_component_name("component1a"));
        assert!(operator_functions(SyntaxKind::PERCENT).contains(&ConventionName::Mod));
        assert!(operator_functions(SyntaxKind::PERCENT_EQ).contains(&ConventionName::ModAssign));
    }
}
