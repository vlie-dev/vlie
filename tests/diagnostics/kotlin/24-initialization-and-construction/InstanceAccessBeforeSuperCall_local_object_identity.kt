//! tests: K24005 local-object-identity
//! verdict: kotlinc 2.5.0 reject h=8b17695a0f10f2cd INSTANCE_ACCESS_BEFORE_SUPER_CALL@9:54
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

open class ValueBase(value: Any)

fun memberRead() {
    class Local : ValueBase(object : Any() { val y = x }) { val x = 1 } //~ K24005 local-object-identity
}

fun objectRead() {
    class Local : ValueBase(object : Any() { val x = 2; val y = x }) { val x = 1 }
}

fun capturedRead() {
    val x = 2
    class Local : ValueBase(object : Any() { val y = x }) { val x = 1 }
}
