//! verdict: kotlinc 2.4.20 reject h=fe2cf4b5b87f7a45 CLASSIFIER_REDECLARATION@5:7 CLASSIFIER_REDECLARATION@9:11
// ===== file: First.kt =====
package p

class A
// ===== file: Second.kt =====
package p

typealias A = Int
       // ^ K05002 cross-file-class-and-typealias
