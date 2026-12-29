//! tests: K24005 after-super
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=46b21c731178ddc5
open class Base(val n: Int)

class D(val x: Int) : Base(x) {
    val y = x + 1
    init {
        val z = y + 1
    }
}
