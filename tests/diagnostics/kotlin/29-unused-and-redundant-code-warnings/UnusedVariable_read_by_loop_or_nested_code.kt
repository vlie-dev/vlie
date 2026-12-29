//! tests: K29001 read-by-loop-or-nested-code
//! options: -Wextra
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=97f56f81679c2625
// Each local is read by a loop's own condition or the code after the loop, a
// local function, an anonymous function, a callable reference, a string
// template, a `when` subject, an index or a `finally`.
fun use(value: Any?) {}

fun next(): String? = null

fun readByDoWhileCondition() {
    do {
        val line = next()
    } while (line != null)
}

fun readAfterForLoop(items: List<Int>): Int {
    var last = 0
    for (item in items) {
        last = item
    }
    return last
}

fun counter(limit: Int) {
    var i = 0
    while (i < limit) {
        i++
    }
}

fun readByLocalFunction(): Int {
    val seed = 1
    fun helper() = seed
    return helper()
}

fun readByAnonymousFunction(): () -> Unit {
    val seed = 1
    return fun() { use(seed) }
}

fun readByCallableReference(): () -> Int {
    val text = "abc"
    return text::length
}

fun readByTemplate(): String {
    val first = 1
    val second = 2
    return "$first and ${second + 1}"
}

fun whenSubject(n: Int): Int {
    return when (val shifted = n + 1) {
        1 -> 2
        else -> 3
    }
}

fun indexed(cells: IntArray) {
    val index = 0
    val value = 2
    cells[index] = value
}

fun readByFinally() {
    var result: String? = null
    try {
        result = next()
    } finally {
        use(result)
    }
}
