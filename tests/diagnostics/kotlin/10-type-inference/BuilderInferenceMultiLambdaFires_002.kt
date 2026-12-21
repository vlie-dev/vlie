// K10007: three builder-shaped lambda arguments — the restriction fires once
// per lambda past the first (the second and the third), not just once.
class Box<T> {
    fun set(item: T) {}
}

fun <T> build3(a: Box<T>.() -> Unit, b: Box<T>.() -> Unit, c: Box<T>.() -> Unit): Box<T> {
    val box = Box<T>()
    box.a()
    box.b()
    box.c()
    return box
}

fun use() {
    val x = build3({ }, { }, { })
         // ^^^^^^^^^^^^^^^^^^^^^ K10003
                     // ^^^ K10007
                          // ^^^ K10007
}
