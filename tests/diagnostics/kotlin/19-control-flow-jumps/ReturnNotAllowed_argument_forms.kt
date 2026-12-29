//! tests: K19009 argument-forms
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=24929883f68a11e8
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

inline fun now(a: Int = 0, block: () -> Unit) = block()

fun f() {
    now(block = { return })
    now(1, ({ return }))
    now l@{ return }
    now(block = { return }, a = 1)
}
