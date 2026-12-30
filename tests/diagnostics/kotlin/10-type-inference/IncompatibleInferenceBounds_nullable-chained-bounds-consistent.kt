//! tests: K10004 nullable-chained-bounds-consistent
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=ca58474bfc7cfaa5
open class Animal
class Cat : Animal()
class Box<T>(var value: T)

fun <A, B : A?> link(a: Box<A>, b: B) {}

fun useIt(animals: Box<Animal>, cat: Cat) {
    link(animals, cat)
    link(animals, null)
}
