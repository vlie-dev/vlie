//! tests: K09016 type-parameter-named-as-package
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=917cea89798deb3f
// ===== file: lib.kt =====
package p

class Helper

fun helper(): Int = 1

val property: Int = 1
// ===== file: sub.kt =====
package p.sub

fun deep(): Int = 1
// ===== file: main.kt =====
package q

class User<p> {
    val call: Int = p.helper()
    val read: Int = p.property
    val created: p.Helper = p.Helper()
    val deep: Int = p.sub.deep()

    fun method(): Int = p.helper()

    inner class In {
        val inner: Int = p.helper()
    }
}

fun <p> function(): Int = p.helper() + p.sub.deep()

val <p> List<p>.extension: Int get() = p.property
