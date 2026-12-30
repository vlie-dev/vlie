//! verdict: kotlinc 2.4.20 reject h=3200b9c0fb5d11ba UNRESOLVED_REFERENCE@4:18 UNRESOLVED_REFERENCE@6:14 UNRESOLVED_REFERENCE@11:12
//! tests: K06001 unresolved-type-in-cast-and-pattern
fun classify(a: Any): Int {
    val w = a as Widget
              // ^^^^^^ K06001
    if (a is Gizmo) {
          // ^^^^^ K06001
        return 1
    }
    return when (a) {
        is Doohickey -> 2
        // ^^^^^^^^^ K06001
        else -> 0
    }
}
