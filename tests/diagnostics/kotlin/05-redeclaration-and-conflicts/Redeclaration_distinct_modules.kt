//! verdict: kotlinc 2.4.20 accept h=2d41e8ea54203563
//! expect: none
//! tests: K05001 distinct-modules
//! tests: K05002 distinct-modules
// No single-invocation kotlinc verdict: modules :a and :b are separate compilations.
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
