//! verdict: kotlinc 2.4.20 reject h=916af396fe8c16ea ARGUMENT_TYPE_MISMATCH@9:27
//! tests: K10005 expected-result-outside-bound
class Base
class Other

class Holder {
    fun <U : Base> make(u: U): U = u
    fun f(o: Other) {
        val x: Any = make(o)
                  // ^^^^^^^ K10005
    }
}
