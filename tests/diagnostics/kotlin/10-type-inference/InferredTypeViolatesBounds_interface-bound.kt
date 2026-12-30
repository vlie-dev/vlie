//! verdict: kotlinc 2.4.20 reject h=0de9a0bd9b41b26d CANNOT_INFER_PARAMETER_TYPE@8:22 ARGUMENT_TYPE_MISMATCH@8:26
//! tests: K10005 interface-bound
interface Named
class Elem

class Holder {
    fun <U : Named> reg(u: U) {}
    fun f(e: Elem) { reg(e) }
                  // ^^^^^^ K10005
}
