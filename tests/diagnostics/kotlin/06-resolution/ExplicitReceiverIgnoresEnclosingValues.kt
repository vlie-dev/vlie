//! verdict: kotlinc 2.4.20 reject h=8313ef3d5e0c9d14 INITIALIZER_TYPE_MISMATCH@28:27 INITIALIZER_TYPE_MISMATCH@29:28 INITIALIZER_TYPE_MISMATCH@30:32 INITIALIZER_TYPE_MISMATCH@31:31 INITIALIZER_TYPE_MISMATCH@39:29
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
import java.io.OutputStream
import java.io.Serializable

class Callable : Serializable {
    operator fun invoke(value: Int): Int = value
}

fun String.out(value: Int): String = this + value
fun String.prop(value: Int): String = this + value
fun String.callable(value: Int): String = this + value
fun String.entry(value: Int): String = this + value
fun String.handler(value: Int): Int = value

typealias Handler = String.(Int) -> String

class Holder<T>(val out: OutputStream, val prop: T, val callable: Callable, val handler: Handler) {
    fun use(input: String) {
        val a: String = input.out(1)
        val b: String = input.prop(1)
        val c: String = input.callable(1)
        val d: String = input.handler(1)
        val e: Int = callable(1)
        fun String.local(value: Int): String = this + value
        val f: String = input.local(1)
        val wrongOut: Int = input.out(1) //~ K08001
        val wrongProp: Int = input.prop(1) //~ K08001
        val wrongCallable: Int = input.callable(1) //~ K08001
        val wrongHandler: Int = input.handler(1) //~ K08001
    }
}

enum class Entries {
    entry;
    fun use(input: String): String = input.entry(1)
    fun check(input: String) {
        val wrongEntry: Int = input.entry(1) //~ K08001
    }
}
