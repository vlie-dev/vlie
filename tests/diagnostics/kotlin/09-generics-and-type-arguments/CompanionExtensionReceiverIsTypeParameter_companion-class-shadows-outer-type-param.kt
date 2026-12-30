//! verdict: kotlinc 2.4.20 accept h=0854d64b2d054e9f
//! expect: none
//! tests: K09015 companion-class-shadows-outer-type-param
class Box<T> {
    companion object {
        class T
        fun T.extFun() {}
    }
}
