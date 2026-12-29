//! verdict: kotlinc 2.4.20 accept h=5292be265fe7c769
//! tests: K10005 argument-within-class-bound
//! expect: none
open class Animal
class Dog : Animal()

class Holder {
    fun <U : Animal> keep(u: U) {}
    fun f(d: Dog) { keep(d) }
}
