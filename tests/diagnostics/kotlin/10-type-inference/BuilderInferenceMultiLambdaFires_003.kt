// K10007: the multi-lambda restriction also applies to a generic method
// (not just a top-level generic function) with two builder-shaped lambda
// parameters for its own type parameter.
class Box<T> {
    fun set(item: T) {}
}

class Assembler {
    fun <T> assemble(first: Box<T>.() -> Unit, second: Box<T>.() -> Unit): Box<T> {
        val b = Box<T>()
        b.first()
        b.second()
        return b
    }
}

fun use() {
    val a = Assembler()
    val x = a.assemble({ }, { })
         // ^^^^^^^^^^^^^^^^^^^^ K10003
                         // ^^^ K10007
}
