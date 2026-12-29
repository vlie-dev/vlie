//! tests: K11008 non-trailing-vararg-and-spread
//! verdict: kotlinc 2.4.20 accept h=4054dbbcb0f26dd8 REDUNDANT_SPREAD_OPERATOR_IN_NAMED_FORM_IN_FUNCTION@18:40
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun join(vararg parts: String, sep: String = ",", prefix: String = ""): String =
    prefix + parts.joinToString(sep)

fun choose(x: Int): Int = x
fun choose(vararg xs: Int): Int = xs.size

fun use(arr: Array<String>, ints: IntArray): String {
    val a = join("a", "b", prefix = "[")
    val b = join(*arr, sep = "-")
    val c = join("head", *arr, sep = "-")
    val d = join(parts = arrayOf("a", "b"), sep = "-")
    val e = join(prefix = "[", parts = *arr)
    val f = join(*emptyArray(), sep = "-")
    val g = join(parts = emptyArray(), sep = "-")
    val n: Int = choose(*ints)
    return a + b + c + d + e + f + g + n
}
