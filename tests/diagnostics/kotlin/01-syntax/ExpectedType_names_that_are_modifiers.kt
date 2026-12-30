//! expect: none
//! tests: K01010 names-that-are-modifiers
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class out
class Two<A, B>
class OutParameter<out : Any, B>(val value: out)
class Reified<reified>(val value: reified)
class Variant<out out>(private val value: out)
fun <reified> identity(value: reified): reified = value

val last: List<out>? = null
val both: Two<out, out>? = null
val number: Int = OutParameter<Int, String>(1).value
val text: String = Reified("").value
val call: List<out> = listOf<out>()
