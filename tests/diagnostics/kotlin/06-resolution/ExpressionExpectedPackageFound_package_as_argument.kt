//! verdict: kotlinc 2.4.20 reject h=995f6f7a0af2ce9f EXPRESSION_EXPECTED_PACKAGE_FOUND@11:14
//! tests: K06010 package-as-argument
// ===== file: lib.kt =====
package net.tool

class Gadget
// ===== file: main.kt =====
fun take(a: Any) {}

fun call() {
    take(net.tool)
      // ^^^^^^^^ K06010
}
