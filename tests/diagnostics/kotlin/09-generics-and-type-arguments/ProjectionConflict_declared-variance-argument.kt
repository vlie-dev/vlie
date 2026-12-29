//! verdict: kotlinc 2.4.20 accept h=0fd16111d2938f7a
//! tests: K09007 declared-variance-argument
//! expect: none
open class Animal
class Cat : Animal()

class Producer<out T>(val value: T)
class Consumer<in T> {
    fun take(value: T) {}
}

fun takeAnimals(producer: Producer<Animal>) {}
fun feedCats(consumer: Consumer<Cat>) {}

fun f(cat: Producer<Cat>, animal: Consumer<Animal>) {
    takeAnimals(cat)
    feedCats(animal)
}
