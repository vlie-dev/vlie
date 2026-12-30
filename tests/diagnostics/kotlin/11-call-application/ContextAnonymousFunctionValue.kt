//! verdict: kotlinc 2.5.0 accept h=b8903f34560cfed4
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun invokeContext(callback: context(String) (Int) -> String): String = callback("inline=", 1)

fun contextValues() {
    val format = context(prefix: String) fun (number: Int): String = prefix + number
    val result: String = format("value=", 7)
    val targeted: context(String) (Int) -> String = context(prefix: String) fun (number) = prefix + number
    val second: String = targeted("other=", 8)
    val inlineResult: String = invokeContext(context(prefix: String) fun (number) = prefix + number)
    context(prefix: String)
    fun named(number: Int): String = prefix + number
    val namedResult: String = with("named=") { named(9) }
}
