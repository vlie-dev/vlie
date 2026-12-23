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
