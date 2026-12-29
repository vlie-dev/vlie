//! verdict: kotlinc 2.4.20 accept h=ffb8a78fc12836fd
//! tests: K04002 visible-protected-from-subclass
//! expect: none
open class Base {
    protected val guarded: Int = 0
}

class Sub : Base() {
    fun read() = this.guarded
}
