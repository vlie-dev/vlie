// K10007: a builder-inference call with two builder-shaped lambda arguments
// for the same unresolved type parameter — kotlinc allows at most one.
class Box<T> {
    fun set(item: T) {}
}

fun <T> build(first: Box<T>.() -> Unit, second: Box<T>.() -> Unit): Box<T> {
    val b = Box<T>()
    b.first()
    b.second()
    return b
}

fun use() {
    val x = build({ }, { })
         // ^^^^^^^^^^^^^^^ K10003
                    // ^^^ K10007
}
