//! verdict: kotlinc 2.5.0 reject h=6179437ad7384835 INITIALIZER_TYPE_MISMATCH@9:27 INITIALIZER_TYPE_MISMATCH@11:27 INITIALIZER_TYPE_MISMATCH@13:23 INITIALIZER_TYPE_MISMATCH@22:27 INITIALIZER_TYPE_MISMATCH@42:27 UNSAFE_CALL@62:20 UNSAFE_CALL@68:20 UNSAFE_CALL@74:20
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun castInTry(s: Any) {
    try {
        s as String
    } catch (e: Exception) {
        val bad: String = s //~ K08001 cast-exception-flow
    } finally {
        val bad: String = s //~ K08001 cast-exception-flow
    }
    val bad: String = s //~ K08001 cast-exception-flow
}

fun castInTryAndCatch(s: Any) {
    try {
        s as String
    } catch (e: Exception) {
        s as String
    } finally {
        val bad: String = s //~ K08001 cast-exception-flow
    }
    s.length
}

fun castAtAll(s: Any) {
    try {
        s as String
    } catch (e: Exception) {
        s as String
    } finally {
        s as String
    }
    s.length
}

fun castInTryWithoutCatch(s: Any) {
    try {
        s as String
    } finally {
        val bad: String = s //~ K08001 cast-exception-flow
    }
    s.length
}

fun castInTryAndFinally(s: Any) {
    try {
        s as String
    } finally {
        s as String
    }
    s.length
}

interface Base { val data: Any? }
interface Sub : Base { val foo: Any? }

fun redundantSafeCast(a: Base?) {
    if (a as? Sub != null) {
        a.foo
        (a as? Sub).foo //~ K12004 safe-cast-result
        (a as Sub).foo
    }
    val b = (a as? Sub)?.foo
    if (b != null) {
        a.foo
        (a as? Sub).foo //~ K12004 safe-cast-result
        (a as Sub).foo
    }
    val c = a as? Sub
    if (c != null) {
        a.foo
        (a as? Sub).foo //~ K12004 safe-cast-result
        c.foo
    }
}
