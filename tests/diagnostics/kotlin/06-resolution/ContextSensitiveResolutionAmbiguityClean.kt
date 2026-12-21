//! expect: none
enum class E { A, B }

fun f(e: E): Int = when (e) {
    A -> 1
    B -> 2
}
