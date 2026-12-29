class Box {
    val size: Int = 0
}

fun f(p: Box?): Int {
    var x = p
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
