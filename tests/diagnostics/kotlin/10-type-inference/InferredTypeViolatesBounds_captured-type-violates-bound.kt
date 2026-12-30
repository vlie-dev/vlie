//! verdict: kotlinc 2.5.0 reject h=1cb395b09280cca5 CANNOT_INFER_PARAMETER_TYPE@35:5 ARGUMENT_TYPE_MISMATCH@35:17 CANNOT_INFER_PARAMETER_TYPE@37:5 ARGUMENT_TYPE_MISMATCH@37:14 CANNOT_INFER_PARAMETER_TYPE@39:5 ARGUMENT_TYPE_MISMATCH@39:17 CANNOT_INFER_PARAMETER_TYPE@41:5 ARGUMENT_TYPE_MISMATCH@41:17 CANNOT_INFER_PARAMETER_TYPE@43:5 ARGUMENT_TYPE_MISMATCH@43:20 CANNOT_INFER_PARAMETER_TYPE@45:5 ARGUMENT_TYPE_MISMATCH@45:20 CANNOT_INFER_PARAMETER_TYPE@47:5 ARGUMENT_TYPE_MISMATCH@47:14 CANNOT_INFER_PARAMETER_TYPE@49:5 CANNOT_INFER_PARAMETER_TYPE@49:5 ARGUMENT_TYPE_MISMATCH@49:18 ARGUMENT_TYPE_MISMATCH@49:21 TYPE_MISMATCH@52:5 UPPER_BOUND_VIOLATED@52:5 TYPE_MISMATCH@54:5 UPPER_BOUND_VIOLATED@54:5 UPPER_BOUND_VIOLATED@54:5
open class Animal
class Rock

interface I1
interface I2

interface Self<out S>
class A : Self<A>
class B : Self<B>

class OpenBox<E>(val value: E)
class Producer<out E>(val value: E)
class NullableMulti<out E>(val value: E) where E : I1?, E : I2?

fun <T : Animal> takeOpenBox(b: OpenBox<T>): T = b.value
fun <T : Animal> takeProd(p: Producer<T>): T = p.value
fun <T : Any> takeNonNull(b: OpenBox<T>): T = b.value
fun <T : Any> takeNonNullVal(x: T): T = x
fun <T : Comparable<T>> takeComparable(b: OpenBox<T>): T = b.value
fun <T> needBoth(x: T) where T : I1, T : I2 {}
fun <A : I1, B : I2> needDistinct(a: A, b: B) {}
fun <T : Self<T>> pickSelf(x: T, y: T): T = x
fun <X : Self<X>, Y : Self<Y>> bothSelf(a1: X, a2: X, b1: Y, b2: Y) {}

fun test(
    ob: OpenBox<*>,
    p: Producer<*>,
    boxInAnimal: OpenBox<in Animal>,
    nm: NullableMulti<*>,
    r: Rock,
    a: A,
    b: B,
) {
    takeOpenBox(ob)
 // ^^^^^^^^^^^^^^^ K10005 captured-type-violates-bound
    takeProd(p)
 // ^^^^^^^^^^^ K10005 captured-type-violates-bound
    takeOpenBox(boxInAnimal)
 // ^^^^^^^^^^^^^^^^^^^^^^^^ K10005 captured-type-violates-bound
    takeNonNull(ob)
 // ^^^^^^^^^^^^^^^ K10005 nullable-top-capture-violates-any
    takeNonNullVal(nm.value)
 // ^^^^^^^^^^^^^^^^^^^^^^^^ K10005 nullable-multi-bound-violates-any
    takeComparable(ob)
 // ^^^^^^^^^^^^^^^^^^ K10005 binary-bound-violated
    needBoth(r)
 // ^^^^^^^^^^^ K10005 multi-bound-reported-once
    needDistinct(r, r)
 // ^^^^^^^^^^^^^^^^^^ K10005 distinct-parameters-reported-once-each
 // ^^^^^^^^^^^^^^^^^^ K10005 distinct-parameters-reported-once-each
    pickSelf(a, b)
 // ^^^^^^^^^^^^^^ K10005 recursive-self-bound-lub-violated
    bothSelf(a, b, a, b)
 // ^^^^^^^^^^^^^^^^^^^^ K10005 distinct-parameters-reported-once-each
 // ^^^^^^^^^^^^^^^^^^^^ K10005 distinct-parameters-reported-once-each
}
