//! expect: none
//! verdict: kotlinc 2.5.0 accept h=39f23d0e0ed8ff86
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

abstract class RunnableTask { abstract fun run() }

fun initChecks(value: Any?): Int {
    val a: Int? = 1
    if (value is Int) {
        val task = object : RunnableTask() {
            init { a!! }
            override fun run() = Unit
        }
        task.run()
        val d: Int = value
        return a + d
    }
    return -1
}

fun initChecksUnknown(value: Int?): Int {
    val a: Int? = value
    val task = object : RunnableTask() {
        init { a!! }
        override fun run() = Unit
    }
    task.run()
    return a + 1
}

fun initChecksMutable(value: Int?): Int {
    var a: Int? = value
    val task = object : RunnableTask() {
        init { a!! }
        override fun run() = Unit
    }
    task.run()
    return a + 1
}
