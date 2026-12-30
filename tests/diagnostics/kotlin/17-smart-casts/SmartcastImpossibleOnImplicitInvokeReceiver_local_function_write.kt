//! verdict: kotlinc 2.5.0 reject h=dc3adb4f52a62945 UNSAFE_IMPLICIT_INVOKE_CALL@8:16 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@21:16
fun f(gp: (() -> Int)?): Int {
    var g = gp
    fun reset() {
        g = null
    }
    if (g != null) {
        return g()
            // ^^^ K12006 alias-written-by-closure
    }
    reset()
    return 0
}

fun fExplicitType(gp: (() -> Int)?): Int {
    var g: (() -> Int)? = gp
    fun reset() {
        g = null
    }
    if (g != null) {
        return g()
            // ^^^ K17006 local-function-write
    }
    reset()
    return 0
}
