//! expect: none
interface HasGetValue {
    operator fun getValue(thisRef: Any?, property: Any?): Int
}
interface HasWrongArityGetValue {
    operator fun getValue(): Int
}
interface OneApplicable : HasGetValue, HasWrongArityGetValue

fun f(d: OneApplicable) {
    val x by d
}
