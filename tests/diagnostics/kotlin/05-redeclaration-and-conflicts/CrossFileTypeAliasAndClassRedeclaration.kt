//! verdict: kotlinc 2.4.20 reject h=f133c396817964e4 CLASSIFIER_REDECLARATION@5:11 CLASSIFIER_REDECLARATION@9:7
// ===== file: Alias.kt =====
package p

typealias A = Int
// ===== file: Decl.kt =====
package p

class A
   // ^ K05002
