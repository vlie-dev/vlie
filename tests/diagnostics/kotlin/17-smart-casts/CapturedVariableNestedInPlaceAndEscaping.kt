//! verdict: kotlinc 2.4.20 reject h=49277a84468aa019 SMARTCAST_IMPOSSIBLE@11:27 SMARTCAST_IMPOSSIBLE@20:27 SMARTCAST_IMPOSSIBLE@35:27
// A genuine escaping closure nested inside or wrapping an in-place lambda, or
// an anonymous-object method inside an in-place lambda, still captures the
// local variable and makes smart casts unstable.
fun escapingInsideInPlace(): Int {
    var b: String? = "a"
    run {
        val f = { b = null }
        f()
    }
    if (b != null) return b.length
                       // ^ K17005 nested-lambda-write
    return 0
}

fun inPlaceInsideEscaping(): Int {
    var c: String? = "a"
    val g = { run { c = null } }
    g()
    if (c != null) return c.length
                       // ^ K17005 nested-lambda-write
    return 0
}

fun objectMethodInsideInPlace(): Int {
    var d: String? = "a"
    run {
        val o = object {
            fun m() {
                d = null
            }
        }
        o.m()
    }
    if (d != null) return d.length
                       // ^ K17005 anonymous-object-method-write
    return 0
}
