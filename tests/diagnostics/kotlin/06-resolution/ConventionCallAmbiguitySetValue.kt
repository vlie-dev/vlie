//! expect: none
interface Loggable
interface Cacheable

interface HasIntSetter {
    operator fun getValue(thisRef: Any?, property: Any?): Int
    operator fun setValue(thisRef: Loggable, property: Any?, value: Int)
}
interface HasStringSetter {
    operator fun setValue(thisRef: Cacheable, property: Any?, value: Int)
}
interface BothSetters : HasIntSetter, HasStringSetter

class Holder(val d: BothSetters) : Loggable, Cacheable {
    var v by d
}
