//! verdict: kotlinc 2.4.20 reject h=b27042328b1ed24d NO_ELSE_IN_WHEN@11:19 NO_ELSE_IN_WHEN@17:31 NO_ELSE_IN_WHEN@20:28 NO_ELSE_IN_WHEN@27:9
//! tests: K22006 open-subject-lambda-result
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
enum class E { A, B }

fun <T> make(f: () -> T): T = f()
fun take(f: () -> Any) {}

fun localFunction(s: String) {
    fun inner() = when (s) { //~ K22006 local-function-body
        "a" -> 1
    }
}

fun anonymousFunctions(s: String) {
    val stated = fun(): Int = when (s) { //~ K22006 anonymous-function-body
        "a" -> 1
    }
    val inferred = fun() = when (s) { //~ K22006 anonymous-function-body
        "a" -> 1
    }
}

fun enumInLambda(e: E) {
    run {
        when (e) { //~ K22006 lambda-result-over-enum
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
