//! expect: none
//! tests: K05001 distinct-packages
//! tests: K05002 distinct-packages
//! verdict: kotlinc 2.4.20 accept h=25be0af5b3e624c5
// ===== file: First.kt =====
package p

class A
typealias B = Int
val x = 1
// ===== file: Second.kt =====
package q

class A
typealias B = String
val x = 2
