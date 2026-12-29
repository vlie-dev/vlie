//! verdict: kotlinc 2.4.20 reject h=5dddbfe6674dd7c5 UNRESOLVED_REFERENCE@5:13
//! tests: K09015 named-companion-extension-receiver-is-outer-type-param
class Container<T> {
    companion object Factory {
        fun T.extFun() {}
         // ^ K09015
    }
}
