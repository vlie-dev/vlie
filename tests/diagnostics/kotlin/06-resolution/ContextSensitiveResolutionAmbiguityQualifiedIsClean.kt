//! expect: none
enum class E { A }

class C {
    val A: Int = 1

    fun f(e: E): Int = when (e) {
        E.A -> 1
        else -> 0
    }
}
