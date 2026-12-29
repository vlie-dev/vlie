//! verdict: kotlinc 2.4.20 reject h=3e8c2bbfcd797539 UNRESOLVED_REFERENCE@5:13
//! tests: K09015 companion-extension-property-receiver-is-outer-type-param
class Holder<T> {
    companion object {
        val T.extProp: Int get() = 0
         // ^ K09015
    }
}
