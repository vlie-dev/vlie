//! verdict: kotlinc 2.4.20 reject h=88706e842295cc9f INVISIBLE_REFERENCE@14:12
//! tests: K04004 via-star-import
// ===== file: a/Owner.kt =====
package a

private object Owner

// ===== file: b/User.kt =====
package b

import a.*

fun f(): Any {
    return Owner
        // ^^^^^ K04004
}
