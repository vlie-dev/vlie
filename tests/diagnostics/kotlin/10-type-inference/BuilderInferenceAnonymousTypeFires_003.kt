// K10009: the anonymous-object facet also applies to a generic method (not
// just a top-level generic function) with a builder-shaped lambda parameter
// for its own type parameter.
open class Base

class Box<T> {
    fun set(item: T) {}
}

class Assembler {
    fun <T> assemble(block: Box<T>.() -> Unit): Box<T> {
        val b = Box<T>()
        b.block()
        return b
    }
}

fun use() {
    val a = Assembler()
    val result = a.assemble {
              // ^^^^^^^^^^^^ K10009
        set(object : Base() {})
    }
}
