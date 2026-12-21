// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

include!("token_set_impl.rs");

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_common::SyntaxKind::*;

    #[test]
    fn empty_set_contains_nothing() {
        assert!(!TokenSet::EMPTY.contains(IDENT));
        assert!(!TokenSet::EMPTY.contains(EOF));
    }

    #[test]
    fn single_element() {
        let set = TokenSet::new(&[IDENT]);
        assert!(set.contains(IDENT));
        assert!(!set.contains(L_PAREN));
    }

    #[test]
    fn multiple_elements() {
        let set = token_set![IDENT, L_PAREN, R_PAREN, SEMICOLON];
        assert!(set.contains(IDENT));
        assert!(set.contains(L_PAREN));
        assert!(set.contains(R_PAREN));
        assert!(set.contains(SEMICOLON));
        assert!(!set.contains(L_BRACE));
    }

    #[test]
    fn union_works() {
        let a = token_set![IDENT, L_PAREN];
        let b = token_set![R_PAREN, SEMICOLON];
        let c = a.union(b);
        assert!(c.contains(IDENT));
        assert!(c.contains(L_PAREN));
        assert!(c.contains(R_PAREN));
        assert!(c.contains(SEMICOLON));
    }

    #[test]
    fn operators_not_representable() {
        assert!(!TokenSet::EMPTY.contains(PLUS));
    }

    #[test]
    fn keywords_not_representable() {
        assert!(!TokenSet::EMPTY.contains(ABSTRACT_KW));
    }

    #[test]
    fn boundary_kinds() {
        let set = token_set![QUESTION];
        assert!(set.contains(QUESTION));
    }
}
