//! verdict: kotlinc 2.4.20 reject h=3c8a590fb776b6ed REDECLARATION@5:5 REDECLARATION@9:5
// ===== file: First.kt =====
package p

val x = 1
// ===== file: Second.kt =====
package p

val x = 2
 // ^ K05001 cross-file-property
