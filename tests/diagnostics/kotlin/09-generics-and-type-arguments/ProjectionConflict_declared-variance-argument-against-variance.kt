//! verdict: kotlinc 2.4.20 reject h=c2c09078d1cea2cf ARGUMENT_TYPE_MISMATCH@15:14 ARGUMENT_TYPE_MISMATCH@17:17
//! tests: K09007 declared-variance-argument-against-variance
open class Animal
class Cat : Animal()

class Producer<out T>(val value: T)
class Consumer<in T> {
    fun take(value: T) {}
}

fun takeCats(producer: Producer<Cat>) {}
fun feedAnimals(consumer: Consumer<Animal>) {}

fun f(animal: Producer<Animal>, cat: Consumer<Cat>) {
    takeCats(animal)
 // ^^^^^^^^^^^^^^^^ K11003
    feedAnimals(cat)
 // ^^^^^^^^^^^^^^^^ K11003
}
