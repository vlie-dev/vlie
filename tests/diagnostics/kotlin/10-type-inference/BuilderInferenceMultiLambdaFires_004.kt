// K10007: four builder-shaped lambda arguments — the restriction fires once
// per excess lambda, at the second, third, and fourth lambdas' own ranges.
class Box<T> {
    fun set(item: T) {}
}

fun <T> build4(
    a: Box<T>.() -> Unit,
    b: Box<T>.() -> Unit,
    c: Box<T>.() -> Unit,
    d: Box<T>.() -> Unit,
): Box<T> {
    val box = Box<T>()
    box.a()
    box.b()
    box.c()
    box.d()
    return box
}

fun use() {
    val x = build4({ }, { }, { }, { })
         // ^^^^^^^^^^^^^^^^^^^^^^^^^^ K10003
                     // ^^^ K10007
                          // ^^^ K10007
                               // ^^^ K10007
}
