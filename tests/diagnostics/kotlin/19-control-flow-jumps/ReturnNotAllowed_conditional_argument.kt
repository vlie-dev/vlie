//! verdict: kotlinc 2.4.20 reject h=1fdc62d4e0417700 RETURN_NOT_ALLOWED@8:20
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

inline fun now(block: () -> Unit) = block()

fun f(c: Boolean) {
    now(if (c) { { return } } else { {} }) //~ K19009 conditional-argument
}
