//! verdict: kotlinc 2.4.20 accept h=e858ffac06c32a29
//! tests: K10004 declared-out-variance-infers-common-supertype
//! expect: none
open class Animal
class Cat : Animal()
class Dog : Animal()

class Producer<out T>(val value: T)

fun <X> either(first: Producer<X>, second: Producer<X>): X = first.value

fun f(cat: Producer<Cat>, dog: Producer<Dog>) {
    val animal: Animal = either(cat, dog)
}
