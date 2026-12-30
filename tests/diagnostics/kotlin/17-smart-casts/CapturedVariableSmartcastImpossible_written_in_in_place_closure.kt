//! tests: K17005 written-in-in-place-closure
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=913edd3eadd5d8b4 SENSELESS_COMPARISON@55:28
// A write in a lambda that its callee runs in place, through an inlined
// parameter or a `callsInPlace` contract, is a write of the code around it,
// not of a closure that can run later.
inline fun <T> myRun(block: () -> T): T = block()

fun inlined(): Int {
    var x: String? = null
    myRun { x = "a" }
    if (x != null) return x.length
    return 0
}

fun contract(): Int {
    var x: String? = null
    run { x = "a" }
    if (x != null) return x.length
    return 0
}

fun eachElement(xs: List<String>): Int {
    var x: String? = null
    xs.forEach { x = it }
    if (x != null) return x.length
    return 0
}

fun nestedInPlace(): Int {
    var x: String? = null
    run { run { x = "a" } }
    if (x != null) return x.length
    return 0
}

fun objectInitInPlace(): Int {
    var x: String? = "a"
    run {
        val o = object {
            init {
                x = null
            }
        }
        println(o)
    }
    if (x != null) return x.length
    return 0
}

fun readBeforeLaterInPlaceWrite(xs: List<String>): Int {
    var x: String? = null
    x = "b"
    val first = x.length
    val second = run { if (x != null) x.length else 0 }
    run { x = null }
    var y: String? = null
    y = "c"
    val third = y.length
    xs.forEach { y = it }
    return first + second + third
}
