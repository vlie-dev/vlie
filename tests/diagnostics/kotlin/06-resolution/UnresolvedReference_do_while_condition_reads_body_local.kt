//! verdict: kotlinc 2.4.20 accept h=9f8601bfb292f360
//! tests: K06004 do-while-condition-reads-body-local
//! expect: none
// The condition of a `do`-`while` is in the scope of its body's block, so it
// reads the locals the body declares.
fun next(): String? = null

fun drain() {
    do {
        val line = next()
    } while (line != null)
}

fun countDown(start: Int): Int {
    var rounds = 0
    var left = start
    do {
        val before = left
        left--
        rounds++
    } while (before > 1 && left > 0)
    return rounds
}
