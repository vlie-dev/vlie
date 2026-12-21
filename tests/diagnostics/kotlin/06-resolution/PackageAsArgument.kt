// ===== file: lib.kt =====
package net.tool

class Gadget
// ===== file: main.kt =====
fun take(a: Any) {}

fun call() {
    take(net.tool)
      // ^^^^^^^^ K06010
}
