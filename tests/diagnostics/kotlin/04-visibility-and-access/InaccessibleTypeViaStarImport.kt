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
