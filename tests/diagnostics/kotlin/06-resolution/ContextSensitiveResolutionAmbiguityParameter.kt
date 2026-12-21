enum class E { A }

fun f(e: E, A: Int): Int = when (e) {
    A -> 1
 // ^ K06016
    else -> 0
}
