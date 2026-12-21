// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Efficient bitset for token classification and recovery sets.

use vlie_common::SyntaxKind;

/// A bitset of SyntaxKinds covering kinds 0x0000–0x027F (640 bits = 10×u64).
///
/// Operators (0x0300+) and keywords (0x0400+) are NOT representable —
/// they must be checked separately via `Parser::at()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "SPC-0430 and SPC-0440 specify recovery sets, but no grammar rule builds one yet"
    )
)]
pub(crate) struct TokenSet {
    bits: [u64; 10],
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "bounds `TokenSet`, which no grammar rule builds yet"
    )
)]
const MAX_KIND: u16 = 0x0280;

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "SPC-0430 and SPC-0440 specify recovery sets, but no grammar rule builds one yet"
    )
)]
impl TokenSet {
    /// Empty set containing no kinds.
    pub const EMPTY: TokenSet = TokenSet { bits: [0; 10] };

    /// Create from a list of kinds. Panics if any kind >= 0x0280.
    pub const fn new(kinds: &[SyntaxKind]) -> Self {
        let mut bits = [0u64; 10];
        let mut i = 0;
        while i < kinds.len() {
            let k = kinds[i] as u16;
            assert!(k < MAX_KIND, "TokenSet: kind out of range (>= 0x0280)");
            let word = (k / 64) as usize;
            let bit = k % 64;
            bits[word] |= 1u64 << bit;
            i += 1;
        }
        TokenSet { bits }
    }

    /// Does this set contain `kind`? Returns false for kinds >= 0x0280.
    #[inline]
    pub const fn contains(&self, kind: SyntaxKind) -> bool {
        let k = kind as u16;
        if k >= MAX_KIND {
            return false;
        }
        let word = (k / 64) as usize;
        let bit = k % 64;
        (self.bits[word] >> bit) & 1 == 1
    }

    /// Union of two sets.
    pub const fn union(self, other: TokenSet) -> Self {
        let mut bits = [0u64; 10];
        let mut i = 0;
        while i < 10 {
            bits[i] = self.bits[i] | other.bits[i];
            i += 1;
        }
        TokenSet { bits }
    }
}

/// Macro for constructing TokenSets at compile time.
#[cfg_attr(
    not(test),
    expect(
        unused_macros,
        reason = "SPC-0430 specifies building recovery sets with it, but no grammar rule builds one yet"
    )
)]
macro_rules! token_set {
    [$($kind:expr),* $(,)?] => {
        $crate::parser::token_set::TokenSet::new(&[$($kind),*])
    };
}
