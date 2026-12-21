class Animal
class Rock

class Holder {
    fun <U : Animal> keep(u: U) {}
    fun f(r: Rock) { keep(r) }
                  // ^^^^^^^ K10005
}
