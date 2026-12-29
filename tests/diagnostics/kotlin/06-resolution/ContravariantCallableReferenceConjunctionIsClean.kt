//! expect: none
//! verdict: kotlinc 2.4.20 accept h=af247d6e8cc05b6e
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

// With the right-hand parameter fixed, selection still has to check the receiver.
infix fun <T> Check<T>.conjoin(other: KFunction1<Derived, Boolean>): Check<Derived> = TODO()
infix fun <T> KFunction1<T, Boolean>.conjoin(other: KFunction1<Derived, Boolean>): Check<Derived> = TODO()

fun combineWithFixedArgument(): Check<Derived> = ::acceptsBase conjoin ::acceptsDerived

infix fun <T> Check<T>.compose(other: (Derived) -> Boolean): Check<Derived> = TODO()
infix fun <T> ((T) -> Boolean).compose(other: (Derived) -> Boolean): Check<Derived> = TODO()

fun combineFunctionTypes(): Check<Derived> = ::acceptsBase compose ::acceptsDerived

val top = ::acceptsBase

class Predicates {
    val general = ::acceptsBase
}

fun combineWithInferredReceiver(): Check<Derived> {
    val general = ::acceptsBase
    return general and ::acceptsDerived
}

fun combineWithInferredProperty(): Check<Derived> = top and ::acceptsDerived
fun combineWithInferredMember(owner: Predicates): Check<Derived> = owner.general and ::acceptsDerived
