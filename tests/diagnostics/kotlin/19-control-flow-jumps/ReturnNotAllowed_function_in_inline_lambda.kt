//! tests: K19009 function-in-inline-lambda
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=c48a863cc3a33e87
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

inline fun now(block: () -> Unit) = block()

fun f() {
    now {
        fun g() {
            return
        }
        g()
    }
}
