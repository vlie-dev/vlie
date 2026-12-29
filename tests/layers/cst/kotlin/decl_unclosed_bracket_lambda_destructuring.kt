fun consume(block: (Pair<Int, Int>, Pair<Int, Int>) -> Int) {}

fun unclosed() {
    consume { [x, y], [z, w) -> x + z }
}
