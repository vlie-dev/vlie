//! expect: none
//! tests: K09015 own-type-parameter
class Box<T> {
    companion object {
        fun <T> T.extFun(): T = this
        val <T> T.extProp: T
            get() = this
    }
}
