//! verdict: kotlinc 2.5.0 accept h=8c551d76adbff25b
//! expect: none
//! tests: K05001 distinct-modules
//! tests: K05002 distinct-modules
// ===== file: First.kt =====
// MODULE: :a
package p

class A
val x = 1
// ===== file: Second.kt =====
// MODULE: :b
package p

class A
val x = 2
