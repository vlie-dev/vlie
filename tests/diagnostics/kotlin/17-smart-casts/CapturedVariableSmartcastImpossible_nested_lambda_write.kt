//! verdict: kotlinc 2.5.0 reject h=0ddd2848bd118459 SMARTCAST_IMPOSSIBLE@13:16 UNSAFE_CALL@27:17
class Box {
    val size: Int = 0
}

fun f(p: Box?): Int {
    var x: Box? = p
    val outer = {
        val inner = { x = null }
        inner()
    }
    if (x != null) {
        return x.size
            // ^ K17005 nested-lambda-write
    }
    outer()
    return 0
}

fun inferredAlias(p: Box?): Int {
    var x = p
    val outer = {
        val inner = { x = null }
        inner()
    }
    if (x != null) {
        return x.size
            // ^ K12004 alias-written-by-closure
    }
    outer()
    return 0
}
