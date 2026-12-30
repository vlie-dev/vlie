//! tests: K10005 generic-bound-failure-beside-other-arity
//! verdict: kotlinc 2.4.20 reject h=74dc595a918fb26c CANNOT_INFER_PARAMETER_TYPE@12:5 ARGUMENT_TYPE_MISMATCH@12:10
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
interface Animal
class Rock

fun <T : Animal> keep(value: T) {}
fun keep(value: Rock, count: Int) {}

fun example(value: Rock) {
    keep(value) //~ K10005
}
