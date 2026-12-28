//! verdict: kotlinc 2.4.20 reject h=2c65b7a9bafb8ee2 CLASSIFIER_REDECLARATION@5:7 REDECLARATION@6:5 CLASSIFIER_REDECLARATION@10:7 REDECLARATION@12:5
// ===== file: First.kt =====
package p

class A
val x = 1
// ===== file: Second.kt =====
package p

class A
   // ^ K05002 recovery-after-redeclaration
val x = 2
 // ^ K05001 recovery-after-redeclaration

fun after(): Int = 42
