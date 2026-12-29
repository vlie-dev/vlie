//! tests: K10004 chained-bounds-consistent
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=195fcfa147df65d5
open class Animal
class Cat : Animal()
class Box<T>(var value: T)

fun <A, B : A> link(a: Box<A>, b: B) {}

fun useIt(animals: Box<Animal>, cat: Cat) {
    link(animals, cat)
}
