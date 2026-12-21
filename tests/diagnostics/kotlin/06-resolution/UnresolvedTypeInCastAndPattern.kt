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
