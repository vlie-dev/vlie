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
