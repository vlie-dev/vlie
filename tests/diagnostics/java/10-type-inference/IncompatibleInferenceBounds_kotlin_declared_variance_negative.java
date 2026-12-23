//! tests: J10002 kotlin-declared-variance-is-invariant
//! expect: none
// ===== file: k/Consumer.kt =====
package k

open class Animal
class Cat : Animal()

class Consumer<in T> {
    fun take(value: T) {}
}
// ===== file: Use.java =====
// Java reads a Kotlin `Consumer<in T>` as an invariant `Consumer<T>`, so
// `id(consumerOfAnimal, cat)` infers `T = Animal` from the consumer, as javac
// does, rather than relaxing it to `Cat`.
import k.Animal;
import k.Cat;
import k.Consumer;

class Use {
    static <T> Consumer<T> id(Consumer<T> consumer, T value) {
        return consumer;
    }

    static void feedAnimals(Consumer<Animal> consumer) {}

    void f(Consumer<Animal> consumerOfAnimal, Cat cat) {
        var x = id(consumerOfAnimal, cat);
        Consumer<Animal> y = x;
        feedAnimals(x);
    }
}
