class Base
class Other

class Holder {
    fun <U : Base> make(u: U): U = u
    fun f(o: Other) {
        val x: Any = make(o)
                  // ^^^^^^^ K10005
    }
}
