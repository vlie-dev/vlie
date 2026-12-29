//! verdict: kotlinc 2.4.20 reject h=9f41a92e6ba99abf INVISIBLE_REFERENCE@12:10 INVISIBLE_REFERENCE@16:5
//! tests: K04002 inaccessible-type-recovery-continues
//! tests: K04004 recovery-continues
// ===== file: a/Owner.kt =====
package a

private object Owner

// ===== file: b/User.kt =====
package b

import a.Owner
//~^ K04002

fun f(): Int {
    Owner
 // ^^^^^ K04004
    val local = 5
    return local
}
