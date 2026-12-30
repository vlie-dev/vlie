//! verdict: kotlinc 2.5.0 reject h=e99272c146b9cb8d SMARTCAST_IMPOSSIBLE@10:16
class Box {
    val size: Int = 0
}

fun f(p: Box?): Int {
    var x: Box? = p
    val reset = { x = null }
    if (x != null) {
        return x.size
            // ^ K17005 lambda-write
    }
    reset()
    return 0
}
