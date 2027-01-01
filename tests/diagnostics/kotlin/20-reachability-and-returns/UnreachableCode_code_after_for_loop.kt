//! enable: K20003
//! tests: K20003 code-after-for-loop
//! expect: none
// A `for` loop ends when its iterator is exhausted, so the code after it is
// reachable, whether the loop binds one name or destructures.
fun sumOf(items: List<Int>): Int {
    var total = 0
    for (item in items) {
        total += item
    }
    return total
}

fun firstsOf(pairs: List<Pair<Int, Int>>): Int {
    var total = 0
    for ((first, second) in pairs) {
        total += first + second
    }
    return total
}

fun nested(rows: List<List<Int>>): Int {
    var count = 0
    for (row in rows) {
        for (cell in row) {
            if (cell == 0) continue
            count++
        }
    }
    return count
}
