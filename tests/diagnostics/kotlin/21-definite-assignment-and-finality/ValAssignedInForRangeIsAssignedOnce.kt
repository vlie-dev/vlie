//! tests: K21002 val-assigned-in-for-range
//! expect: none
// A `for` loop evaluates its range expression once, before the first
// iteration, so the `val` each branch of that expression assigns is assigned
// once on every path and never again by a later iteration.
fun pick(flag: Boolean, list: List<Int>): Int {
    val chosen: Int
    for (x in if (flag) { chosen = 1; list } else { chosen = 2; list }) {
    }
    return chosen
}

fun pickPair(flag: Boolean, pairs: List<Pair<Int, Int>>): Int {
    val chosen: Int
    var total = 0
    for ((first, second) in if (flag) { chosen = 1; pairs } else { chosen = 2; pairs }) {
        total += first + second
    }
    return chosen + total
}
