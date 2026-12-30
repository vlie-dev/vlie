//! verdict: kotlinc 2.4.20 reject h=8571961d146fa455 UNRESOLVED_REFERENCE@5:13
//! tests: K09015 companion-extension-receiver-is-outer-type-param
class Box<T> {
    companion object {
        fun T.extFun() {}
         // ^ K09015
    }
}
