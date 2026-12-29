//! tests: K10004 contravariant-direction-resolves-from-upper-bounds
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=a7b8fcb62c2bf5dd
// A type variable occurring only contravariantly in the call's return type
// resolves from its upper bounds (taking their greatest lower bound regardless
// of argument order and forming a canonical intersection for incomparable
// interfaces, normalizing mixed nullable/non-null bounds).
open class Animal {
    fun breathe() {}
}

class Cat : Animal() {
    fun meow() {}
}

interface I1 {
    fun f1()
}

interface I2 {
    fun f2()
}

class Both : I1, I2 {
    override fun f1() {}
    override fun f2() {}
}

class Consumer<in T> {
    fun take(value: T) {}
}

class Producer<out T>(val value: T)

fun <T> mergeConsumers(a: Consumer<T>, b: Consumer<T>): Consumer<T> = a
fun <T> wrapConsumer(a: Consumer<T>, b: Consumer<T>): Producer<Consumer<T>> = Producer(a)
fun <T> makeHandler(a: (T) -> Unit, b: (T) -> Unit): (T) -> Unit = a
fun <T> acceptConsumer(seed: T, fallback: Consumer<T>): Consumer<T> = fallback
fun <T> intersectUpper(a: Consumer<T>, b: Consumer<T>): T = TODO()
fun <T> withConsumers(a: Consumer<T>, b: Consumer<T>, f: (T) -> Unit): Consumer<T> = a
fun <T> withSeedCallback(seed: T, c: Consumer<T>, f: (T) -> Unit): Consumer<T> = c
fun takeI1(x: I1) {}

fun useContravariant(
    cat: Cat,
    animal: Animal,
    cAnimal: Consumer<Animal>,
    cCat: Consumer<Cat>,
    cI1: Consumer<I1>,
    cI1Null: Consumer<I1?>,
    cI2: Consumer<I2>,
) {
    val first = mergeConsumers(cAnimal, cCat)
    first.take(cat)

    val reversed = mergeConsumers(cCat, cAnimal)
    reversed.take(cat)

    val intersected = mergeConsumers(cI1, cI2)
    intersected.take(Both())

    val intersectedRev = mergeConsumers(cI2, cI1)
    intersectedRev.take(Both())

    val mixed = intersectUpper(cI1Null, cI2)
    takeI1(mixed)

    val mixedRev = intersectUpper(cI2, cI1Null)
    takeI1(mixedRev)

    val wrapped = wrapConsumer(cAnimal, cCat)
    wrapped.value.take(cat)

    val handler = makeHandler({ _: Animal -> }, { _: Cat -> })
    handler(cat)

    val narrowed: Consumer<Cat> = acceptConsumer(cat, cAnimal)
    narrowed.take(cat)

    val widened: Consumer<Animal> = acceptConsumer(cat, cAnimal)
    widened.take(animal)

    withConsumers(cAnimal, cCat) { it.meow() }
    withConsumers(cCat, cAnimal) { it.meow() }
    withSeedCallback(cat, cAnimal) { it.breathe() }
}
