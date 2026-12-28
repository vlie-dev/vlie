//! verdict: kotlinc 2.4.20 reject h=c983b54981c4e837 REDECLARATION@5:5 REDECLARATION@9:5
// ===== file: First.kt =====
package p

val x = 1
// ===== file: Second.kt =====
package p

val x = 2
 // ^ K05001
