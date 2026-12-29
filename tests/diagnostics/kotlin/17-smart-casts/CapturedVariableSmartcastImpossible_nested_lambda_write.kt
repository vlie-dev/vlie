class Box {
    val size: Int = 0
}

fun f(p: Box?): Int {
    var x = p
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
