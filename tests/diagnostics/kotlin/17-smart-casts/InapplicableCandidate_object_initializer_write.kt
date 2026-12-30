//! verdict: kotlinc 2.5.0 reject h=6e5933f984edbe04 ARGUMENT_TYPE_MISMATCH@19:25 ARGUMENT_TYPE_MISMATCH@44:21 ARGUMENT_TYPE_MISMATCH@52:21
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

abstract class RunnableTask { abstract fun run() }

fun sumOf(a: Int, b: Int): Int = a + b

fun initWrites(value: Any?): Int {
    var a: Int?
    if (value is Int) {
        a = 2
        val task = object : RunnableTask() {
            init { a = null }
            override fun run() = Unit
        }
        task.run()
        val d: Int = value
        return sumOf(d, a) //~ K11003 object-init-write
    }
    return -1
}

fun initKeepsType(value: Any?): Int {
    var a: Int?
    if (value is Int) {
        a = 2
        val task = object : RunnableTask() {
            init { a = 3 }
            override fun run() = Unit
        }
        task.run()
        return sumOf(value, a)
    }
    return -1
}

fun initDoesNotAlwaysAssert(value: Int?, condition: Boolean): Int {
    val a = value
    val task = object : RunnableTask() {
        init { if (condition) a!! }
        override fun run() = Unit
    }
    return sumOf(1, a) //~ K11003 object-init-write
}

fun creationDoesNotInvokeMethod(value: Int?): Int {
    val a = value
    val task = object : RunnableTask() {
        override fun run() { a!! }
    }
    return sumOf(1, a) //~ K11003 object-init-write
}
