//! verdict: kotlinc 2.4.20 reject h=9ca9aa6b824f19e6 SMARTCAST_IMPOSSIBLE@9:16 SMARTCAST_IMPOSSIBLE@26:16 UNSAFE_CALL@47:17
fun later(action: () -> Unit) { action() }

fun lambdaWrite(): Int {
    var x: String? = "a"
    fun x(v: Int): Int = v
    if (x != null) {
        later { x = null }
        return x.length
//~^ K17005
    }
    return 0
}

fun memberWrite(): Int {
    var x: String? = "a"
    fun x(v: Int): Int = v
    if (x != null) {
        val reset = object : Runnable {
            override fun run() {
                fun x(v: Int): Int = v
                x = null
            }
        }
        reset.run()
        return x.length
//~^ K17005
    }
    return 0
}

fun functionCallOnly(): Int {
    var x: String? = "a"
    fun x(v: Int): Int = v
    if (x != null) {
        later { x(1) }
        return x.length
    }
    return 0
}

fun inPlaceWrite(other: String?): Int {
    var x: String? = "a"
    fun x(v: Int): Int = v
    if (x != null) {
        run { x = other }
        return x.length
//~^ K12004
    }
    return 0
}
