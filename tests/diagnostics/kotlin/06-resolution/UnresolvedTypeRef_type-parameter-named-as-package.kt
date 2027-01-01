//! tests: K06001 type-parameter-named-as-package
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=72ed6fd5b1860fbe
// ===== file: lib.kt =====
package p

open class Base

class Helper {
    class Inner
}

// ===== file: main.kt =====
package q

open class Box<T>

class User<p>(val given: p.Helper) : Box<p.Helper>() {
    val member: p.Helper? = null
    val nested: p.Helper.Inner? = null

    fun test(value: Any): Boolean = value is p.Helper

    inner class In {
        val inner: p.Helper? = null
    }
}

class Derived<p> : p.Base()

fun local() {
    class In<p> : p.Base() {
        val local: p.Helper? = null
    }
}

fun <p> function(value: p.Helper): p.Helper {
    val local: p.Helper = value
    return local
}

val <p> Box<p>.extension: p.Helper? get() = null
