//! verdict: kotlinc 2.4.20 reject h=06b1dcc8ca2ac73c REDECLARATION@9:13
// ===== file: First.kt =====
package p

val x = 1
// ===== file: Second.kt =====
package p

private val x = 2
         // ^ K05001 cross-file-private-collides-with-public
