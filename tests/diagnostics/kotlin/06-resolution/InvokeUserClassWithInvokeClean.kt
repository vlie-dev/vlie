//! expect: none
class Callable {
    operator fun invoke() {}
}

fun f(c: Callable) {
    c()
}
