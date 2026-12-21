enum class E { A }

fun f(e: E): Int {
    val A = 5
    return when (e) {
        A -> 1
     // ^ K06016
        else -> 0
    }
}
