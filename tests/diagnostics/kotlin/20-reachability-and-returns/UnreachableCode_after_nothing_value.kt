//! verdict: kotlinc 2.5.0 accept h=47a46f098a4183ee UNUSED_EXPRESSION@5:5 UNUSED_EXPRESSION@18:9 UNUSED_EXPRESSION@26:5 UNUSED_EXPRESSION@32:9
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun afterParameter(value: Nothing): Int {
    value
    println() //~ K20003 after-nothing-value
}

fun afterProperty(value: Holder): Int {
    value.end
    println() //~ K20003 after-nothing-value
}

class Holder(val end: Nothing)

fun insideTry(value: Nothing): Int {
    try {
        value
        println() //~ K20003 after-nothing-value
    } finally {
        println()
    }
}

fun nullableValue(value: Nothing?): Int {
    value
    return 1
}

fun caught(value: Nothing): Int {
    try {
        value
    } catch (e: Exception) {
        return 1
    }
}
