//! verdict: kotlinc 2.4.20 reject h=ddf644f3c839b371 CLASSIFIER_REDECLARATION@5:11 CLASSIFIER_REDECLARATION@9:7
// ===== file: Alias.kt =====
package p

typealias A = Int
// ===== file: Decl.kt =====
package p

class A
   // ^ K05002 cross-file-typealias-and-class
