//! varies: a closure writes null and the guarded inferred alias is a property receiver
//! verdict: kotlinc 2.5.0 reject h=4ba85d3969f59451 UNSAFE_CALL@11:17
class Box {
    val size: Int = 0
}

fun f(p: Box?): Int {
    var x = p
    val reset = { x = null }
    if (x != null) {
        return x.size
            // ^ K12004 alias-written-by-closure
    }
    reset()
    return 0
}
