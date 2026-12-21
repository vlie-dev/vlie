//! expect: none
open class Base {
    protected val guarded: Int = 0
}

class Sub : Base() {
    fun read() = this.guarded
}
