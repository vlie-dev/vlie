//! tests: K18002 equals-in-object-expression-before-2-5
//! language-version: 2.4
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=364503da358109f2 INAPPLICABLE_OPERATOR_MODIFIER_WARNING@9:5
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

val compared = object {
    operator fun equals(o: Int): Boolean = true
}
