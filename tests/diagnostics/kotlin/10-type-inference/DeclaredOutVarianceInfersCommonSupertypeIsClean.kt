//! expect: none
open class Animal
class Cat : Animal()
class Dog : Animal()

class Producer<out T>(val value: T)

fun <X> either(first: Producer<X>, second: Producer<X>): X = first.value

fun f(cat: Producer<Cat>, dog: Producer<Dog>) {
    val animal: Animal = either(cat, dog)
}
