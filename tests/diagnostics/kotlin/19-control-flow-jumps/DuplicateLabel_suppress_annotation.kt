//! tests: K19008 suppress-annotation
//! verdict: kotlinc 2.4.20 accept h=c972602907db7000
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

@Suppress("LABEL_NAME_CLASH")
fun hidden(c: Boolean) {
    a@ while (c) {
        a@ while (c) { break@a }
    }
}

fun reported(c: Boolean) {
    a@ while (c) {
        a@ while (c) { break@a } //~ K19008 unsuppressed-sibling
    }
}
