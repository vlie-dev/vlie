//! verdict: kotlinc 2.4.20 reject h=fe103cd7aab00742 UNRESOLVED_REFERENCE@4:17
class Box<T> {
    companion object {
        fun <U> T.extFun(u: U) {}
             // ^ K09015 unrelated-own-type-param
    }
}
