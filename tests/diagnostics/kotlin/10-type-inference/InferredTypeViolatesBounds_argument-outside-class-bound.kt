//! verdict: kotlinc 2.4.20 reject h=f02bd3b79c99c3fd CANNOT_INFER_PARAMETER_TYPE@8:22 ARGUMENT_TYPE_MISMATCH@8:27
//! tests: K10005 argument-outside-class-bound
class Animal
class Rock

class Holder {
    fun <U : Animal> keep(u: U) {}
    fun f(r: Rock) { keep(r) }
                  // ^^^^^^^ K10005
}
