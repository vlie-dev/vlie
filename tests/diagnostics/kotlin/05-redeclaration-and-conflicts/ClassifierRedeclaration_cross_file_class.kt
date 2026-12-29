//! verdict: kotlinc 2.4.20 reject h=6d9e904fdd806fe6 CLASSIFIER_REDECLARATION@5:7 CLASSIFIER_REDECLARATION@9:7
// ===== file: First.kt =====
package p

class A
// ===== file: Second.kt =====
package p

class A
   // ^ K05002 cross-file-class
