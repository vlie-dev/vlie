//! verdict: kotlinc 2.4.20 reject h=c725b884f3e0307b REDECLARATION@6:9 REDECLARATION@10:11
// ===== file: First.kt =====
package p

typealias MyInt = Int
val Int.unit: Long get() = 1L
// ===== file: Second.kt =====
package p

val MyInt.unit: Long get() = 2L
       // ^^^^ K05001 typealias-expanded-receiver
