//! expect: none
open class Base(val n: Int)

class D(val x: Int) : Base(x) {
    val y = x + 1
    init {
        val z = y + 1
    }
}
