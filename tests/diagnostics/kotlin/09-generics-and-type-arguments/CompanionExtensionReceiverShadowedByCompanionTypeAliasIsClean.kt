//! expect: none
//! tests: K09015 companion-typealias-shadows-outer-type-param
class Box<T> {
    companion object {
        typealias T = String
        fun T.extFun() {}
    }
}
