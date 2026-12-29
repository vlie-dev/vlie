//! verdict: kotlinc 2.4.20 reject h=0072b89b9c8fbd4d NO_ELSE_IN_WHEN@10:19 NO_ELSE_IN_WHEN@16:31 NO_ELSE_IN_WHEN@19:28 NO_ELSE_IN_WHEN@26:9
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
enum class E { A, B }

fun <T> make(f: () -> T): T = f()
fun take(f: () -> Any) {}

fun localFunction(s: String) {
    fun inner() = when (s) { //~ K22006
        "a" -> 1
    }
}

fun anonymousFunctions(s: String) {
    val stated = fun(): Int = when (s) { //~ K22006
        "a" -> 1
    }
    val inferred = fun() = when (s) { //~ K22006
        "a" -> 1
    }
}

fun enumInLambda(e: E) {
    run {
        when (e) { //~ K22006
            E.A -> 1
        }
    }
}

fun openInLambda(s: String) {
    make {
        when (s) {
            "a" -> 1
        }
    }
    take {
        when (s) {
            "a" -> 1
        }
    }
    val r = run {
        when (s) {
            "a" -> 1
        }
    }
    val f: () -> Unit = {
        when (s) {
            "a" -> 1
        }
    }
}

fun openInBlockBody(s: String) {
    fun inner() {
        when (s) {
            "a" -> 1
        }
    }
    val anonymous = fun() {
        when (s) {
            "a" -> 1
        }
    }
}
