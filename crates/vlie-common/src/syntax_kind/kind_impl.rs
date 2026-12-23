// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::SyntaxKind;

impl SyntaxKind {
    /// Returns `true` for trivia tokens: whitespace, newlines, and comments.
    #[inline]
    pub fn is_trivia(self) -> bool {
        matches!(
            self,
            Self::WHITESPACE
                | Self::NEWLINE
                | Self::LINE_COMMENT
                | Self::BLOCK_COMMENT
                | Self::DOC_COMMENT
        )
    }

    /// Returns `true` for any keyword token (0x0400–0x08FF).
    #[inline]
    pub fn is_keyword(self) -> bool {
        let v = self as u16;
        (0x0400..=0x08FF).contains(&v)
    }

    /// Returns `true` for any operator token (0x0300–0x03FF).
    #[inline]
    pub fn is_operator(self) -> bool {
        let v = self as u16;
        (0x0300..=0x03FF).contains(&v)
    }

    /// Returns `true` for any literal token (0x0100–0x01FF).
    #[inline]
    pub fn is_literal(self) -> bool {
        let v = self as u16;
        (0x0100..=0x01FF).contains(&v)
    }

    /// Returns `true` for any Java composite node kind (0x1000–0x1FFF).
    #[inline]
    pub fn is_java_node(self) -> bool {
        JAVA_NODE_RANGE.contains(&(self as u16))
    }

    /// Returns `true` for any Kotlin composite node kind (0x2000–0x2FFF).
    #[inline]
    pub fn is_kotlin_node(self) -> bool {
        KOTLIN_NODE_RANGE.contains(&(self as u16))
    }
}

/// The reserved discriminant block for Java composite nodes.
pub(super) const JAVA_NODE_RANGE: std::ops::RangeInclusive<u16> = 0x1000..=0x1FFF;

/// The reserved discriminant block for Kotlin composite nodes.
pub(super) const KOTLIN_NODE_RANGE: std::ops::RangeInclusive<u16> = 0x2000..=0x2FFF;
