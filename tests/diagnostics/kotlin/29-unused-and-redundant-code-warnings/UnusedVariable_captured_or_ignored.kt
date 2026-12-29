//! tests: K29001 captured-or-ignored
//! options: -Wextra
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e03aae3f395bf718
fun use(value: Any?) {}

fun call(block: () -> Unit) {
    block()
}

fun capturedByLambda() {
    var z = 1
    val read = { use(z) }
    z = 3
    call(read)
}

fun writtenByLambda(): Int {
    var total = 0
    call { total = 5 }
    return total
}

fun capturedByObject(): Any {
    var hits = 0
    val counter = object {
        fun bump() {
            hits++
        }
    }
    hits = 2
    return counter
}

fun ignored(items: List<Int>, pair: Pair<Int, Int>) {
    val (_, second) = pair
    use(second)
    try {
        use(items)
    } catch (e: Exception) {
    }
    for (item in items) {
    }
}

fun invoked(): Int {
    val make = { 7 }
    return make()
}

fun localFunction(): Int {
    fun helper() = 1
    return 2
}
