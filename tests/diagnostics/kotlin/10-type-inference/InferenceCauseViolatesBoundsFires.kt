//! verdict: kotlinc 2.4.20 reject h=a65c2dc7a583c60f CANNOT_INFER_PARAMETER_TYPE@10:5 ARGUMENT_TYPE_MISMATCH@10:10
open class Animal
class Dog : Animal()
class Rock

fun <U : Animal> keep(u: U) {}

fun test(d: Dog, r: Rock) {
    keep(d)
    keep(r)
 // ^^^^^^^ K10005
}
