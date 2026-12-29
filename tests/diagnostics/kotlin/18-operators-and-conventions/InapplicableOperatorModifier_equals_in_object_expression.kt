//! language-version: 2.5
//! verdict: kotlinc 2.4.20 reject h=e34c9e96a72b4cdc INAPPLICABLE_OPERATOR_MODIFIER@7:5
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

val compared = object {
    operator fun equals(o: Int): Boolean = true //~ K18002 equals-in-object-expression
}
