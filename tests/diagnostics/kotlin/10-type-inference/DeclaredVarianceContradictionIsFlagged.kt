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
