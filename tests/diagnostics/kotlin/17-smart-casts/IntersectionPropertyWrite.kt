//! verdict: kotlinc 2.5.0 reject h=c5cd876409b2b076 ARGUMENT_TYPE_MISMATCH@26:21 VAL_REASSIGNMENT@32:11
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

interface A {
    val foo: Any?
}

interface C: A {
    override val foo: String
}
interface B: A {
    override var foo: String?
}

fun requireText(text: String) = text.length

fun test(a: A) {
    if (a is B && a is C) {
        a.foo = ""
        a.foo = null
        val text: String? = a.foo
    }
    if (a is C && a is B) {
        a.foo = null
        requireText(a.foo) //~ K11003 argument-type-mismatch
    }
}

fun readOnly(a: A) {
    if (a is C) {
        a.foo = "" //~ K21002 val-reassignment
    }
}
