//! verdict: kotlinc 2.4.20 accept h=4b36a7d762ed7cfa
//! tests: K06001 package-qualified-type
//! expect: none
// ===== file: lib.kt =====
package com.example

object Registry
// ===== file: main.kt =====
fun f() {
    val x = com.example.Registry
}
