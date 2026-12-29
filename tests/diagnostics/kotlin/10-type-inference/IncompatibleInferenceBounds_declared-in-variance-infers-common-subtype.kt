//! verdict: kotlinc 2.4.20 accept h=045d4e907d011be6
//! tests: K10004 declared-in-variance-infers-common-subtype
//! expect: none
open class Animal
class Cat : Animal()

class Consumer<in T> {
    fun take(value: T) {}
}

fun <X> both(first: Consumer<X>, second: Consumer<X>, value: X) {
    first.take(value)
    second.take(value)
}

fun f(animal: Consumer<Animal>, cat: Consumer<Cat>) {
    both(animal, cat, Cat())
}
