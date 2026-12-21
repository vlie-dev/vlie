enum class E { A }

class C {
    val A: Int = 1

    fun f(e: E): Int = when (e) {
        A -> 1
     // ^ K06016
        else -> 0
    }
}
