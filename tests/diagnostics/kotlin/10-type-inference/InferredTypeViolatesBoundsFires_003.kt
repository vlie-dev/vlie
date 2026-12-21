interface Named
class Elem

class Holder {
    fun <U : Named> reg(u: U) {}
    fun f(e: Elem) { reg(e) }
                  // ^^^^^^ K10005
}
