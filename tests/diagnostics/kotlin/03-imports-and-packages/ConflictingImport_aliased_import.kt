//! verdict: kotlinc 2.4.20 accept h=96829ed9fda7e35b
//! tests: K03005 aliased-import
//! expect: none
// ===== file: a.kt =====
package a
class C
// ===== file: b.kt =====
package b
class C
// ===== file: main.kt =====
import a.C
import b.C as BC

fun use(first: C, second: BC): Pair<C, BC> = first to second
