//! verdict: kotlinc 2.4.20 reject h=d7006c9dd054abb3 INVISIBLE_REFERENCE@12:10 INVISIBLE_REFERENCE@16:12
//! tests: K04002 inaccessible-type-bare-reference
//! tests: K04004 bare-reference
// ===== file: a/Owner.kt =====
package a

private object Owner

// ===== file: b/User.kt =====
package b

import a.Owner
//~^ K04002

fun f(): Any {
    return Owner
        // ^^^^^ K04004
}
