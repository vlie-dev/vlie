//! verdict: kotlinc 2.5.0 reject h=03573e1e7fee0c03 UNRESOLVED_REFERENCE_WRONG_RECEIVER@10:40 INITIALIZER_TYPE_MISMATCH@12:20 UNRESOLVED_REFERENCE_WRONG_RECEIVER@19:51 INITIALIZER_TYPE_MISMATCH@21:20 UNRESOLVED_REFERENCE_WRONG_RECEIVER@27:58 INITIALIZER_TYPE_MISMATCH@29:23 UNRESOLVED_REFERENCE_WRONG_RECEIVER@37:38 INITIALIZER_TYPE_MISMATCH@39:20 NONE_APPLICABLE@45:44
//! tests: K06011 wrong-receiver-candidate-result
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun <T> outer(block: () -> T): T = block()
fun <T> middle(block: () -> T): T = block()
fun String.pick(): String = this

fun wrongExtension() {
    val result = outer { middle { true.pick() } } //~ K06011
    val good: String = result
    val bad: Int = result //~ K08001
}

class TextHolder { val action: String.() -> String = { "" } }
class LongHolder { val action: Long.() -> Int = { 1 } }

fun wrongFunctionProperty(outer: TextHolder, inner: LongHolder) {
    val result = with(outer) { with(inner) { true.action() } } //~ K06011
    val good: String = result
    val bad: Int = result //~ K08001
}

interface Scope<T> { fun List<T>.own(): T }

fun wrongMemberExtension(outer: Scope<Int>, inner: Scope<String>) {
    val result = with(outer) { with(inner) { listOf(1.0).own() } } //~ K06011
    val good: Int = result
    val bad: String = result //~ K08001
}

val mixedAction: Double.() -> Double = { 0.0 }
class MixedHolder { val mixedAction: Long.() -> Int = { 1 } }

fun wrongMixedValue(holder: MixedHolder) {
    val mixedAction: String.() -> String = { "" }
    val result = with(holder) { true.mixedAction() } //~ K06011
    val good: Double = result
    val bad: Int = result //~ K08001
}

class ArityHolder { val arityAction: Long.() -> Int = { 1 } }
fun wrongDifferentArity(holder: ArityHolder) {
    val arityAction: String.(Int) -> String = { "" }
    val result: Any? = with(holder) { true.arityAction() } //~ K11003
}
