//! tests: K11002 inherited-invoke-of-implicit-factory-result
//! verdict: kotlinc 2.4.20 accept h=73e1e3f48a3c01ee
//! expect: none
// ===== file: factory/Provider.kt =====
package factory

class Value(val text: String)
fun interface Provider<T> : () -> T? {
    companion object
}
fun interface Chain : () -> Value? {
    companion object
}
fun Provider.Companion.create(text: String) = Provider { Value(text) }
fun Chain.Companion.create(text: String) = Chain { Value(text) }
fun Chain.Companion.make(text: String = "") = create(text)
// ===== file: client/Use.kt =====
package client

import factory.*

fun <T> assertEquals(actual: T, expected: T) {}
fun use() {
    assertEquals(Chain.create("a").invoke(), Value("a"))
    assertEquals(Provider.create("a").invoke(), Value("a"))
    assertEquals(Chain.make().invoke(), Value("a"))
    val a: Value? = Chain.create("b")()
    val b: Value? = Provider.create("b")()
}
