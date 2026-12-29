//! verdict: kotlinc 2.4.20 reject h=15423147f6f1db84 DELEGATE_SPECIAL_FUNCTION_MISSING@15:22 CANNOT_INFER_PARAMETER_TYPE@15:25
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
import kotlin.reflect.KProperty

class Box<T>

operator fun <V> Box<Int>.getValue(owner: Any?, property: KProperty<*>): V = null!!

fun fitting(box: Box<Int>) {
    val text: String by box
}

fun other(box: Box<String>) {
    val text: String by box //~ K16006 receiver-type-argument
}
