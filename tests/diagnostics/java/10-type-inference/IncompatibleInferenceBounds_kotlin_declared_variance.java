// ===== file: k/Producer.kt =====
package k

open class Animal
class Cat : Animal()

class Producer<out T>(val value: T)
class Consumer<in T> {
    fun take(value: T) {}
}
// ===== file: Use.java =====
// Java has no declaration-site variance: a Kotlin `Producer<out T>` or
// `Consumer<in T>`, and the standard library's `Pair<out A, out B>`, are
// invariant to javac, so each call pins `T` to two different types.
import k.Animal;
import k.Cat;
import k.Consumer;
import k.Producer;
import kotlin.Pair;

class Use {
    static <T> void pass(Producer<T> from, Consumer<T> to) {}

    static <T> Producer<T> keep(Producer<T> producer, T value) {
        return producer;
    }

    static <T> T pick(Pair<T, String> first, Pair<T, String> second) {
        return first.getFirst();
    }

    void f(Producer<Cat> cats, Consumer<Animal> animals, Animal animal,
            Pair<Integer, String> number, Pair<Double, String> decimal) {
        pass(cats, animals);
//      ^ J10002 kotlin-declared-variance
        keep(cats, animal);
//      ^ J10002 kotlin-declared-variance
        pick(number, decimal);
//      ^ J10002 kotlin-declared-variance
    }
}
