//! verdict: kotlinc 2.4.20 reject h=701cffcb6dde9146 EXPRESSION_EXPECTED_PACKAGE_FOUND@9:17
//! tests: K06010 package-in-expression-position
// ===== file: lib.kt =====
package com.example

class Thing
// ===== file: main.kt =====
fun f() {
    val x = com.example
         // ^^^^^^^^^^^ K06010
}
