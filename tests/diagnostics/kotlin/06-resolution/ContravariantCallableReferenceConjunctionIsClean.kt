//! expect: none
//! verdict: kotlinc 2.4.20 accept h=3725aeca24b4d143
// Reduced from Hamkrest's conjunction of function references (#3498).
import kotlin.reflect.KFunction1

class Result
interface Check<in T> : (T) -> Result

infix fun <T> Check<T>.and(other: Check<T>): Check<T> = TODO()
infix fun <T> KFunction1<T, Boolean>.and(other: Check<T>): Check<T> = TODO()
infix fun <T> Check<T>.and(other: KFunction1<T, Boolean>): Check<T> = TODO()
infix fun <T> KFunction1<T, Boolean>.and(other: KFunction1<T, Boolean>): Check<T> = TODO()

open class Base
class Derived : Base()

fun acceptsBase(value: Base): Boolean = true
fun acceptsDerived(value: Derived): Boolean = true

fun combine(): Check<Derived> {
    val combined: Check<Derived> = ::acceptsBase and ::acceptsDerived
    return combined
}

fun combineWithTypedReceiver(): Check<Derived> {
    val general: KFunction1<Base, Boolean> = ::acceptsBase
    return general and ::acceptsDerived
}
