//! tests: K11003 package-qualified-binary-functions-are
//! verdict: kotlinc 2.4.20 accept h=137457dc9b2c2255
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun ordinary(): Int = kotlin.math.abs(-7)
fun generic(): List<String> = kotlin.collections.listOf("x")

class RandomScope {
    fun Random(seed: Int): String = seed.toString()
}
class KotlinScope(val random: RandomScope)

fun shadow(kotlin: KotlinScope): String = kotlin.random.Random(42)
