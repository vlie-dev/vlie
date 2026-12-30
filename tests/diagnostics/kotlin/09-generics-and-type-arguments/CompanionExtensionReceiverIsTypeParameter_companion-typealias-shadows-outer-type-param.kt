//! verdict: kotlinc 2.4.20 accept h=90bae6a195b94a5e
//! expect: none
//! tests: K09015 companion-typealias-shadows-outer-type-param
class Box<T> {
    companion object {
        typealias T = String
        fun T.extFun() {}
    }
}
