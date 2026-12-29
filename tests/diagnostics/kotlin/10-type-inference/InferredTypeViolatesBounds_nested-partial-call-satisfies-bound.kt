//! tests: K10005 nested-partial-call-violates-bound
//! tests: K10005 nested-unknown-recovery
//! verdict: kotlinc 2.4.20 reject h=276de71c7e030536 CANNOT_INFER_PARAMETER_TYPE@16:5 ARGUMENT_TYPE_MISMATCH@16:10 UNRESOLVED_REFERENCE@18:16
//! tests: K10005 nested-partial-call-satisfies-bound
//! tests: K10005 nested-partial-call-unknown-child
open class Animal
class Dog : Animal()
class Rock
class Box<T>(var value: T)

fun <T> boxOf(x: T): Box<T> = Box(x)
fun <U : Animal> keep(b: Box<U>) {}

fun test(d: Dog, r: Rock) {
    keep(boxOf(d))
    keep(boxOf(r))
 // ^^^^^^^^^^^^^^ K10005 nested-partial-call-violates-bound
    keep(boxOf(missing)) //~ K06004
}
