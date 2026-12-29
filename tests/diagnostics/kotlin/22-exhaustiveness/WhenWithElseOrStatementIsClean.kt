//! tests: K22006 else-branch
//! expect: none
fun a(c: Boolean): Int = when {
    c -> 1
    else -> 0
}

enum class E { A, B }

fun b(e: E): Int = when (e) {
    E.A -> 1
    E.B -> 2
}

fun c(flag: Boolean) {
    when {
        flag -> {}
    }
}
