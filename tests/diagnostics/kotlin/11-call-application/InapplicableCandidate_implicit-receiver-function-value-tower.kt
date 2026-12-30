//! tests: K11003 implicit-receiver-function-value-tower
//! verdict: kotlinc 2.5.0 accept h=26ad589f0ef2a0ef RETURN_VALUE_NOT_USED_COERCION@95:9 RETURN_VALUE_NOT_USED_COERCION@100:9
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Target(val text: String)
class Member {
    fun it(value: Int): Int = value
}

fun callback(target: Target?, actions: List<Target.((String) -> String) -> String>): List<String?> =
    actions.map { target?.it { word -> word.uppercase() } }

fun captured(target: Target, actions: List<Target.(Int) -> String>): List<String> =
    actions.map { run { target.it(1) } }

fun memberWins(member: Member, actions: List<Member.(Int) -> String>): List<Int> =
    actions.map { member.it(1) }

fun Target.it(value: String): String = text + value

fun fallback(target: Target, actions: List<Target.(Int) -> String>): List<String> =
    actions.map { target.it("value") }

fun nullable(target: Target?, actions: List<Target?.(Int) -> String>): List<String> =
    actions.map { target.it(1) }

fun nullableNamed(target: Target?, actions: List<Target?.(Int) -> String>): List<String> =
    actions.map { action -> target.action(1) }

object Registry
class Comp { companion object }
fun objects(calls: List<Registry.() -> Unit>, companions: List<Comp.Companion.() -> Unit>) {
    calls.forEach { Registry.it() }
    companions.forEach { Comp.it() }
}

fun enclosing(target: Target, calls: List<Target.(Int) -> String>, inner: List<Target.(String) -> Int>) {
    calls.forEach {
        listOf(1).forEach { val result: String = target.it(1) }
        inner.forEach { val result: String = target.it(1) }
    }
}

class Fallback
fun Fallback.it(value: Int): Int = value
fun Fallback.it(callback: (String) -> Int): Int = callback("x")
fun nullableFallback(target: Fallback, actions: List<(Fallback.(Int) -> String)?>): List<Int> =
    actions.map { target.it(1) }
fun nullableSafeFallback(target: Fallback?, actions: List<(Fallback.(Int) -> String)?>): List<Int?> =
    actions.map { target?.it(1) }
fun nullableCallbackFallback(target: Fallback, actions: List<(Fallback.((Int) -> Int) -> Int)?>): List<Int> =
    actions.map { target.it { n -> n.length } }

fun letCalls(target: Target, block: Target.() -> Unit, optional: (Target.() -> Unit)?) {
    block.let { target.it() }
    optional?.let { target.it() }
    block.let { act -> target.act() }
}

class Holder { val h: Target?.() -> Int = { 1 } }
fun Holder.nullableProperty(t: Target?): Int = t.h()

fun Fallback.act(value: Int): Int = value
fun Fallback.act(callback: (String) -> Int): Int = callback("x")
fun namedFallback(target: Fallback, actions: List<(Fallback.(Int) -> String)?>): List<Int> =
    actions.map { act -> target.act(1) }
fun namedCallbackFallback(target: Fallback, actions: List<(Fallback.((Int) -> Int) -> Int)?>): List<Int> =
    actions.map { act -> target.act { n -> n.length } }

fun capturedNamed(target: Target, action: Target.(Int) -> String): String {
    class Inner { fun call(): String = target.action(1) }
    return Inner().call()
}

class ShadowTarget
fun declaredShadow(b: ShadowTarget, xs: List<ShadowTarget.() -> Unit>, ys: List<(ShadowTarget.() -> Unit)?>) {
    xs.forEach { listOf(1).forEach { it -> b.it() } }
    xs.forEach { val it = 1; b.it() }
    xs.forEach { listOf(1).forEach { it -> listOf("").forEach { b.it() } } }
    xs.forEach { ys.forEach { it -> b.it() } }
}
fun declaredFunctionShadow(t: ShadowTarget, xs: List<ShadowTarget.(Int) -> String>) {
    xs.forEach {
        fun ShadowTarget.it(x: String): Int = x.length
        val result: String = t.it(1)
    }
}
fun declaredWins(t: ShadowTarget, xs: List<ShadowTarget.() -> String>): List<Int> =
    xs.map { val it: ShadowTarget.() -> Int = { 1 }; t.it() }
fun declaredParameterWins(t: ShadowTarget, xs: List<ShadowTarget.() -> String>, ys: List<ShadowTarget.() -> Int>): List<Int> =
    xs.flatMap { ys.map { it -> t.it() } }
fun classBoundary(b: ShadowTarget, xs: List<ShadowTarget.() -> Unit>) {
    xs.forEach { listOf(1).forEach {
        object : Runnable { override fun run() { b.it() } }
    } }
}
fun classArgument(t: ShadowTarget, xs: List<ShadowTarget.(Int) -> String>, ys: List<ShadowTarget.(String) -> Int>) {
    xs.forEach { ys.forEach {
        object : Runnable { override fun run() { val result: String = t.it(1) } }
    } }
}
fun classDeclaredWins(b: ShadowTarget, xs: List<ShadowTarget.() -> String>, ys: List<ShadowTarget.() -> Int>) {
    xs.forEach { ys.forEach { it ->
        class Local { fun call(): Int = b.it() }
        Local().call()
    } }
}
fun nestedClassBoundary(b: ShadowTarget, xs: List<ShadowTarget.() -> Unit>) {
    xs.forEach { listOf(1).forEach {
        class Local {
            fun run() {
                class Nested { fun call() { b.it() } }
                Nested().call()
            }
        }
        Local().run()
    } }
}
fun declaredCallbackShadow(t: ShadowTarget, xs: List<ShadowTarget.(Int, (String) -> Int) -> Int>) {
    xs.forEach {
        val it: ShadowTarget.(String, (Int) -> Int) -> Int = { x, callback -> callback(x.length) }
        val result: Int = t.it(1) { word -> word.length }
    }
}
fun nullableDeclaredShadow(t: ShadowTarget?, xs: List<ShadowTarget?.() -> Int>): List<Int> =
    xs.map { val it = 1; t.it() }
