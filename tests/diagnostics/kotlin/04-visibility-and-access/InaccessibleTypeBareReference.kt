// ===== file: a/Owner.kt =====
package a

private object Owner

// ===== file: b/User.kt =====
package b

import a.Owner

fun f(): Any {
    return Owner
        // ^^^^^ K04004
}
