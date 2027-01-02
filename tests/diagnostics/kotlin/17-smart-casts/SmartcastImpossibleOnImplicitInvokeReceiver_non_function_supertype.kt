//! verdict: kotlinc 2.5.0 reject h=56f49b1bc86f299c CANNOT_CHECK_FOR_ERASED@5:14 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@6:9
fun f() {
    var g: Any = {}
    val reset = { g = 1 }
    if (g is () -> Unit) {
        g()
     // ^^^ K17006 non-function-supertype
    }
    reset()
}
