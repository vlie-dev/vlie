//! tests: K06010 function-names-hide-no-package
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=38c621bf70eec162
// ===== file: Objects.kt =====
package a

object B {
    val x = 1
}

val prop = 1

// ===== file: Main.kt =====
package main

class T {
    fun a() {}

    fun member(): Int = a.B.x.plus(1)

    fun topLevel(): Int = a.prop.plus(1)
}
