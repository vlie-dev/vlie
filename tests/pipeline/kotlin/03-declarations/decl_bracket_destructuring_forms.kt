fun consume(block: (Pair<Int, Int>) -> Unit) {}

fun bracketForms(pair: Pair<Int, Int>, pairs: List<Pair<Int, Int>>) {
    val [first, second: Int] = pair
    consume { [index, value] -> println(index + value) }
    [val p, var q] = pair
    for ([left, right] in pairs) {
        consume { [x, y] -> println(x + y + left + right + first + second) }
    }
}
