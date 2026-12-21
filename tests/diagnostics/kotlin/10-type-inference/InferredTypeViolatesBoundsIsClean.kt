//! expect: none
open class Animal
class Dog : Animal()

class Holder {
    fun <U : Animal> keep(u: U) {}
    fun f(d: Dog) { keep(d) }
}
