//! tests: K09006 resolved-type-bounds
//! verdict: kotlinc 2.5.0 reject h=b261129328981583 UPPER_BOUND_VIOLATED@13:18 UPPER_BOUND_VIOLATED@15:29 UPPER_BOUND_VIOLATED@18:26 UPPER_BOUND_VIOLATED@19:34
open class Base
class Box<T : Base>
class NonNull<T : Any>
class Func<T : (Int) -> Int>
class Dependent<A, B : A>

fun local() {
    class Good : Base()
    class Other
    val good: Box<Good>? = null
    val bad: Box<Other>? = null //~ K09006
}
fun <T> variable(x: NonNull<T>) {} //~ K09006
fun <T : Any> validVariable(x: NonNull<T>) {}
fun compatible(x: Func<(Any) -> Int>) {}
fun incompatible(x: Func<(String) -> Int>) {} //~ K09006
fun sibling(x: Dependent<String, Int>) {} //~ K09006
fun validSibling(x: Dependent<Number, Int>) {}
