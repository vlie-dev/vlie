//! tests: K09015 shadowed-outer-type-parameter
//! expect: none
class Box<T> {
    companion object {
        fun <T> T.extFun(): T = this
        val <T> T.extProp: T get() = this
    }
}
