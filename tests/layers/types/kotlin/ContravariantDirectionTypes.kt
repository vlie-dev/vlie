package p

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

class Consumer<in T> {
    fun take(value: T) {}
}

class Producer<out T>(val value: T)

fun <T> acceptConsumer(seed: T, fallback: Consumer<T>): Consumer<T> = fallback
fun <T> acceptProducer(seed: T, fallback: Consumer<T>): Producer<T> = Producer(seed)
fun <T> mergeConsumers(a: Consumer<T>, b: Consumer<T>): Consumer<T> = a
fun <T> intersectUpper(a: Consumer<T>, b: Consumer<T>): T = TODO()
fun <T> withSeedCallback(seed: T, c: Consumer<T>, f: (T) -> Unit): Consumer<T> = c

fun contravariantResolvesUpper(cat: Cat, cAnimal: Consumer<Animal>) =
    acceptConsumer(cat, cAnimal)

fun covariantResolvesLower(cat: Cat, cAnimal: Consumer<Animal>) =
    acceptProducer(cat, cAnimal)

fun phaseOneContravariantCallback(cat: Cat, cAnimal: Consumer<Animal>) =
    withSeedCallback(cat, cAnimal) { it.breathe() }

fun canonicalIntersectionForward(cI1: Consumer<I1>, cI2: Consumer<I2>) =
    mergeConsumers(cI1, cI2)

fun canonicalIntersectionReversed(cI1: Consumer<I1>, cI2: Consumer<I2>) =
    mergeConsumers(cI2, cI1)

fun mixedNullabilityIntersection(cI1Null: Consumer<I1?>, cI2: Consumer<I2>) =
    intersectUpper(cI1Null, cI2)
