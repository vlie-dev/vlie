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
