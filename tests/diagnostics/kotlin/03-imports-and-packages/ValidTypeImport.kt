//! expect: none
// ===== file: lib.kt =====
package a.b
class C
// ===== file: main.kt =====
import a.b.C

fun g(c: C) = c
