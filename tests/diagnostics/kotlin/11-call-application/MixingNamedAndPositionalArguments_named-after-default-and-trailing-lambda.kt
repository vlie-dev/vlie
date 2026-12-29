//! tests: K11007 named-after-default-and-trailing-lambda
//! verdict: kotlinc 2.4.20 accept h=3fb86c09d6e0d341
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun foo(a: Int = 0, b: String = "", block: (String) -> Int): Int = block(b) + a

fun pick(a: Int = 0, items: List<String>, b: Int = 1): Int = items.size + a + b

fun applyFn(a: Int = 0, fn: (String) -> Int, b: Int = 1): Int = fn("hi") + a + b

fun <T> genericNamed(tag: String = "", value: T, fn: (T) -> Int): Int = fn(value)

fun <T, R> withReceiver(receiver: T, block: T.() -> R): R = receiver.block()

fun <T, R> withParam(receiver: T, block: (T) -> R): R = block(receiver)

fun mixed(a: Int, b: Int = 1, c: String = "", block: (String) -> Int): Int = a + b + block(c)

class Host {
    fun foo(a: Int = 0, b: String = "", block: (String) -> Int): Int = block(b) + a
    fun pick(a: Int = 0, items: List<String>, b: Int = 1): Int = items.size + a + b
    fun applyFn(a: Int = 0, fn: (String) -> Int, b: Int = 1): Int = fn("hi") + a + b
}

class Box(val a: Int = 0, val items: List<String> = emptyList(), val fn: (String) -> Int = { 0 })

fun String.ext(a: Int = 0, items: List<String>): Int = length + a + items.size

fun use(host: Host): Int {
    val n1: Int = foo(a = 1) { it.length }
    val n2: Int = pick(items = emptyList())
    val n3: Int = applyFn(fn = { it.length })
    val n4: Int = genericNamed(value = "hello") { it.length }
    val n5: Int = genericNamed(fn = { it.length }, value = "hello")
    val n6: Int = mixed(a = 1, 2) { it.length }
    val n7: Int = host.foo(a = 1) { it.length }
    val n8: Int = host.pick(items = emptyList())
    val n9: Int = host.applyFn(fn = { it.length })
    val n10: Int = "hi".ext(items = emptyList())
    val n11: Int = withReceiver(1) { this }
    val n12: Int = withParam(1) { it }
    val b1 = Box(items = emptyList())
    val b2 = Box(a = 1) { it.length }
    return n1 + n2 + n3 + n4 + n5 + n6 + n7 + n8 + n9 + n10 + n11 + n12 + b1.a + b2.a
}
