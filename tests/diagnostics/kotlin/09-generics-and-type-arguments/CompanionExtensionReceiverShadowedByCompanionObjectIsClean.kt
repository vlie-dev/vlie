//! expect: none
//! tests: K09015 companion-object-shadows-outer-type-param
class Box<T> {
    companion object {
        object T
        fun T.extFun() {}
    }
}
