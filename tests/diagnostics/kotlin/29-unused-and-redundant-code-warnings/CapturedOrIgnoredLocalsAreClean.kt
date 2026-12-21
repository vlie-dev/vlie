//! tests: K29001 captured-or-ignored
//! enable: K29001, K29002, K29003, K29004
//! expect: none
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
