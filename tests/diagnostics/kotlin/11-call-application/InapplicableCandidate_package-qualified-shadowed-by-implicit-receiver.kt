//! tests: K11003 package-qualified-shadowed-by-implicit-receiver
//! verdict: kotlinc 2.4.20 accept h=447ef1ad46c9e6a4
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class MathScope { fun abs(text: String): Int = text.length }
class KotlinScope(val math: MathScope = MathScope())
class P
val P.kotlin: KotlinScope get() = KotlinScope()
class H(val kotlin: KotlinScope = KotlinScope())

fun P.extensionProperty(): Int = kotlin.math.abs("x")
fun H.receiverMember(): Int = kotlin.math.abs("x")
fun receiverLambda(h: H): Int = with(h) { kotlin.math.abs("x") }
val extensionLambda: P.() -> Int = { kotlin.math.abs("x") }

class Other
fun Other.unrelatedReceiver(): Int = kotlin.math.abs(-7)
