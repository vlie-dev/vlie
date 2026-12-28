//! verdict: kotlinc 2.4.20 reject h=cb2518e90855a552 REDECLARATION@5:5 REDECLARATION@9:5
// ===== file: Second.kt =====
package p

val x = 2
// ===== file: First.kt =====
package p

val x = 1
 // ^ K05001 cross-file-property-reversed
