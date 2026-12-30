//! verdict: kotlinc 2.5.0 reject h=bfc63ea86653d830 SMARTCAST_IMPOSSIBLE@12:16 UNSAFE_CALL@25:17
class Box {
    val size: Int = 0
}

fun f(p: Box?): Int {
    var x: Box? = p
    fun reset() {
        x = null
    }
    if (x != null) {
        return x.size
            // ^ K17005 local-function-write
    }
    reset()
    return 0
}

fun inferredAlias(p: Box?): Int {
    var x = p
    fun reset() {
        x = null
    }
    if (x != null) {
        return x.size
            // ^ K12004 alias-written-by-closure
    }
    reset()
    return 0
}
