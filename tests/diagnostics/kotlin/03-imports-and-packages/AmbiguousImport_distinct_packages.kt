//! verdict: kotlinc 2.4.20 accept h=abc6c3a778d330f6
//! tests: K03007 distinct-packages
//! expect: none
// ===== file: a.kt =====
package a
class C
// ===== file: b.kt =====
package b
class C
// ===== file: main.kt =====
import a.C

fun use(c: C): C = c
