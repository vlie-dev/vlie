//! verdict: kotlinc 2.4.20 reject h=6d819f3e27a9f7d9 ARGUMENT_TYPE_MISMATCH@15:15
//! tests: K10004 declared-variance-contradiction
open class Animal
class Cat : Animal()
class Dog : Animal()

class Producer<out T>(val value: T)
class Consumer<in T> {
    fun take(value: T) {}
}

fun <X> pass(from: Producer<X>, to: Consumer<X>) {}

fun f(cat: Producer<Cat>, dog: Consumer<Dog>) {
    pass(cat, dog)
 // ^^^^^^^^^^^^^^ K10004
}
