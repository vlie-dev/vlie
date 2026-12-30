//! tests: K10005 numeric-comparable-bounds-are
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=49992349f56d20c5
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun <T : Comparable<T>> one(value: T): T = value

fun byteLiteral(): Byte = one(1)
fun shortLiteral(): Short = one(1)
fun intLiteral() = one(1)
fun longLiteral() = one(1L)
fun floatLiteral() = one(1f)
fun doubleLiteral() = one(1.0)

fun typedByte(value: Byte) = one(value)
fun typedShort(value: Short) = one(value)
fun typedInt(value: Int) = one(value)
fun typedLong(value: Long) = one(value)
fun typedFloat(value: Float) = one(value)
fun typedDouble(value: Double) = one(value)

fun stringLiteral() = one("a")
fun charLiteral() = one('c')
