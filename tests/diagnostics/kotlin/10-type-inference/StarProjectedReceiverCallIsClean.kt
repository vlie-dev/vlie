//! expect: none
//! verdict: kotlinc 2.4.20 accept h=b20d50ec8024631d
//! tests: K10005 star-projected-receiver-satisfies-bound
open class Animal
class Dog : Animal()

interface I1
interface I2

class BoundedBox<E : Animal>(val value: E)
class OpenBox<E>(val value: E)
class PairBox<A, B>(val first: A, val second: B)
class BoundedProducer<out E : Animal>(val value: E)
class Key<K>
class MixedMulti<out E>(val value: E) where E : I1?, E : I2
class BoundedCompBox<E : Comparable<E>>(val value: E)

fun <T : Animal> BoundedBox<T>.extAnimal(): T = value
fun <T : Animal> BoundedProducer<T>.extProdAnimal(): T = value
fun <T : Animal> takeBox(b: BoundedBox<T>): T = b.value
fun <T : Animal> takeBoundedProd(p: BoundedProducer<T>): T = p.value
fun <T : Animal> takeOpenBox(b: OpenBox<T>): T = b.value
fun <T : Any> takeNonNull(x: T): T = x
fun <T : Comparable<T>> takeComp(b: BoundedCompBox<T>): T = b.value
fun <T> id(x: T): T = x
fun <V> keyId(k: Key<in OpenBox<V>>): Key<in OpenBox<V>> = k
fun <V> unwrapKey(k: Key<in OpenBox<V>>): OpenBox<V>? = null
fun <T, N> tagged(b: OpenBox<T>, n: N): PairBox<OpenBox<T>, N> = PairBox(b, n)
fun <U, V> takeOne(x: PairBox<OpenBox<U>, V>, v: V): PairBox<OpenBox<U>, V> = x

fun test(
    bb: BoundedBox<*>,
    bp: BoundedProducer<*>,
    ob: OpenBox<*>,
    boxOutDog: OpenBox<out Dog>,
    boxInAnimal: OpenBox<in Animal>,
    keyInBoxOutDog: Key<in OpenBox<out Dog>>,
    keyInBoxInAnimal: Key<in OpenBox<in Animal>>,
    mixed: MixedMulti<*>,
    comp: BoundedCompBox<*>,
    ml: MutableList<*>,
) {
    val a1: Animal = bb.extAnimal()
    val a2: Animal = bp.extProdAnimal()
    val a3: Animal = takeBox(bb)
    val a4: Animal = takeBoundedProd(bp)
    val a5: Animal = takeOpenBox(boxOutDog)
    val a6: OpenBox<out Dog> = id(boxOutDog)
    val a7: OpenBox<in Animal> = id(boxInAnimal)
    val a8: Key<*> = id(keyInBoxOutDog)
    val a9: Key<in OpenBox<in Animal>> = id(keyInBoxInAnimal)
    val a10: Key<*> = keyId(keyInBoxOutDog)
    val a11: OpenBox<out Dog>? = unwrapKey(keyInBoxOutDog)
    val a12: Any = takeNonNull(mixed.value)
    val a13: I1 = takeNonNull(mixed.value)
    val a14: Comparable<*> = takeComp(comp)
    val a15: PairBox<*, Long> = takeOne(tagged(ob, 1), 1L)
    val a16: MutableList<*> = ml.asReversed()
}
