//! verdict: kotlinc 2.4.20 reject h=aae04077c8330060 VALUE_PARAMETER_WITHOUT_EXPLICIT_TYPE@5:19
//! tests: K10006 untyped-member-lambda
class Holder {
    fun store() {
        val h = { y -> y }
               // ^ K10006
    }
}
