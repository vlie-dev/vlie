//! expect: none
//! tests: K05001 hidden-by-deprecation
//! verdict: kotlinc 2.4.20 accept h=7fcfc39566842541
// ===== file: First.kt =====
package p

val x = 1
// ===== file: Second.kt =====
package p

@Deprecated("", level = DeprecationLevel.HIDDEN)
val x = 2
