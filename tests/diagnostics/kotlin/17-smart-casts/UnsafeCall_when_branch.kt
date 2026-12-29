// A `when` branch smart-casts the subject by its condition, and by the
// conditions before it that failed. A write ends it.
fun subject(x: Any): Int = when (x) {
    is String -> x.length
    is Collection<*> -> x.size
    !is Int -> 0
    else -> x
}
fun nullable(n: String?) {
    when (n) {
        null -> println(n)
        else -> println(n.length)
    }
    when (n) {
        "a", "b" -> println(n.length)
        is String -> println(n.length)
    }
    when (val m = n) {
        null -> {}
        else -> println(m.length)
    }
    when {
        n == null -> {}
        else -> println(n.length)
    }
    when (n) {
        null, "a" -> {}
        else -> println(n.length)
    }
    if (n == "a") println(n.length)
}
fun mismatches(x: Any, n: String?) {
    when (x) {
        is String -> { val a: Int = x }
                                 // ^ K08001 initializer-type
        is Int, is Long -> {}
        !is Double -> {}
        else -> { val b: Int = x }
                            // ^ K08001 initializer-type
    }
    when (n) {
        null -> {}
        is String -> { val c: Int = n }
                                 // ^ K08001 initializer-type
    }
    if (n != "a") println(n.length)
                       // ^ K12004 when-branch
    when (n) {
        "a" -> {}
        else -> println(n.length)
                     // ^ K12004 when-branch
    }
    var y = n
    when (y) {
        null -> {}
        else -> { y = null; println(y.length) }
                                 // ^ K12004 when-branch
    }
}
