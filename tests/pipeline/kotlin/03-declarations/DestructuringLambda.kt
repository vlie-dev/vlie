data class Pair2(val left: Int, val right: String)

fun consume(block: (Pair2, Pair2) -> Unit) {}

fun destructuringLambda() {
    consume { (left, _: String), (val a: Int = left, val b = right) ->
        println(left + a + b.length)
    }
}
