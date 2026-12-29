fun f() {
    val v = fun g(body: suspend () -> Unit) {}

inline fun f(crossinline body: suspend () -> Unit) =
    g<
        Any, Any, Any, Any, Any, Any, Any, Any, Any, Any,
        Any, Any, Any, Any, Any, Any, Any, Any, Any, Any,
    >(body)

fun h() = listOf<
    String
>(1, 2, 3)
}
