fun bar(a: Any) = fun ()

fun outer() {
    bar(fun ())
}
