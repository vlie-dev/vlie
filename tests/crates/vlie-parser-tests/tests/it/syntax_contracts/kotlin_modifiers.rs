// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_syntax_check_kotlin::modifier::{KtModifier, Compatibility, compatibility};

    #[test]
    fn inline_value_conflicts_where_the_compiler_says_so() {
        for conflict in [true, false] {
            assert_eq!(
                compatibility(KtModifier::Inline, KtModifier::Value, conflict)
                    == Compatibility::Incompatible,
                conflict
            );
        }
    }
}
