//! expect: none
//! tests: K09015 companion-class-shadows-outer-type-param
class Box<T> {
    companion object {
        class T
        fun T.extFun() {}
    }
}
