// ===== file: a/Owner.kt =====
package a

private object Owner {
    const val VALUE: Int = 1
}

// ===== file: b/User.kt =====
package b

fun f(): Int {
    return a.Owner.VALUE
          // ^^^^^ K04004
}
