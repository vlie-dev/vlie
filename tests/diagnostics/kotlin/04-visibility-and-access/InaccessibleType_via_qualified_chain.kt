//! verdict: kotlinc 2.4.20 reject h=7b6b854c1e8c5d61 INVISIBLE_REFERENCE@14:14 INVISIBLE_REFERENCE@14:20
//! tests: K04004 via-qualified-chain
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
