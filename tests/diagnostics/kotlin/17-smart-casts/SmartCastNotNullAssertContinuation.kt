fun asserted(x: String?): Int {
    x!!
    return x.length
}

class Stable(val p: String?) {
    fun assertedProperty(): Int {
        this.p!!
        return p.length
    }
}

fun bothBranches(x: String?, c: Boolean): Int {
    if (c) { x!! } else { x!! }
    return x.length
}

fun loopAssertion(x: String?, xs: List<Int>) {
    for (i in xs) { x!! }
    x.length //~ K12004 empty-loop
}
