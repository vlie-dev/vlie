//! verdict: kotlinc 2.4.20 accept h=75e317941ac61bb9
//! tests: K06015 convention-call-unique-arity
//! expect: none
interface HasGetValue {
    operator fun getValue(thisRef: Any?, property: Any?): Int
}
interface HasWrongArityGetValue {
    fun getValue(): Int
}
interface OneApplicable : HasGetValue, HasWrongArityGetValue

fun f(d: OneApplicable) {
    val x by d
}
