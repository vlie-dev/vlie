//! verdict: kotlinc 2.4.20 accept h=aa1d9b67f889e158
//! expect: none
//! tests: K09015 companion-object-shadows-outer-type-param
class Box<T> {
    companion object {
        object T
        fun T.extFun() {}
    }
}
