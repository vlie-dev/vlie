//! expect: none
//! tests: K17004 final-val
open class Base
class Sub : Base() {
    fun only() {}
}

class C(private val value: Base) {
    fun f() {
        if (value is Sub) value.only()
        if (this.value is Sub) this.value.only()
        when (value) {
            is Sub -> value.only()
        }
    }

    fun g() {
        if (value !is Sub) return
        value.only()
    }
}
