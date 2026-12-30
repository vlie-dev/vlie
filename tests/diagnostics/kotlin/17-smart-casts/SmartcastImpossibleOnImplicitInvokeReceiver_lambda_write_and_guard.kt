//! verdict: kotlinc 2.5.0 reject h=595a53dc09a3602e UNSAFE_IMPLICIT_INVOKE_CALL@6:16 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@17:16
fun f(gp: (() -> Int)?, other: Boolean): Int {
    var g = gp
    val reset = { g = null }
    if (g != null && other) {
        return g()
            // ^^^ K12006 alias-written-by-closure
    }
    reset()
    return 0
}

fun fExplicitType(gp: (() -> Int)?, other: Boolean): Int {
    var g: (() -> Int)? = gp
    val reset = { g = null }
    if (g != null && other) {
        return g()
            // ^^^ K17006 lambda-write
    }
    reset()
    return 0
}
