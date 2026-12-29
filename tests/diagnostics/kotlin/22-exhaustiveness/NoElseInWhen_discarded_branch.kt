//! expect: none
//! tests: K22006 discarded-branch
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun f(c: Boolean) {
    if (c) when { c -> 1 } else when { c -> 2 }
    when {
        c -> when { c -> 1 }
    }
    for (i in 0..1) when { c -> 1 }
    try {
        println()
    } finally {
        when { c -> 1 }
    }
}

val inLambda: (Boolean) -> Unit = { c -> when { c -> 1 } }

fun inTry(c: Boolean): Int {
    val v = try {
        1
    } finally {
        when { c -> 1 }
    }
    return v
}
