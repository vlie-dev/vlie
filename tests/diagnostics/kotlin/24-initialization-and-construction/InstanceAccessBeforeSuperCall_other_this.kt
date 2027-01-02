//! tests: K24005 other-this
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=4808fffe9c440770
open class Base(val n: Int)

class Outer {
    val n2 = 1

    inner class Inner : Base(this.n2) {
        val n2 = 2
    }
}

class WithCompanion : Base(this.seed) {
    val seed = 1

    companion object {
        val seed = 2
    }
}
