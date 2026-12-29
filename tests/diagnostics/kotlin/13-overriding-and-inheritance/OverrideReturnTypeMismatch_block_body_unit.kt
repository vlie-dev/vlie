//! tests: K13007 block-body-unit
open class Counter {
    open fun next(): Int = 0
}

class BrokenCounter : Counter() {
    override fun next(): Unit {}
              // ^^^^ K13007
}
