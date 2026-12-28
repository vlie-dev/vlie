//! verdict: kotlinc 2.4.20 accept h=428327c8b4392ac1
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun block(action: () -> Unit) { action() }
fun get(value: Int) {}
fun outer() = block {
    class Local {
        val number: Int get() = 1
        fun call() {
            val value = number
            get(value)
            block {
                val local = number
                get(local)
            }
        }
        val after: Int get() = 2
    }
    val instance = Local()
    get(instance.after)
    instance.call()
}
