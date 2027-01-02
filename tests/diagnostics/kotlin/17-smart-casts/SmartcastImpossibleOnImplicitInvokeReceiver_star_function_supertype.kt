//! verdict: kotlinc 2.5.0 reject h=49babb3d9ad6a484 SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER@6:9 UNSAFE_IMPLICIT_INVOKE_CALL@14:5
fun f(): Int {
    var g: Any = { 1 }
    val reset = { g = 1 }
    if (g is Function0<*>) {
        g()
     // ^^^ K17006 non-function-supertype
    }
    reset()
    return 0
}

fun nullable(callback: Function0<*>?) {
    callback()
 // ^^^^^^^^^^ K12006 nullable-value
}
