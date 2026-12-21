//! expect: none
interface Loggable
interface Cacheable

interface HasIntGetter {
    operator fun getValue(thisRef: Loggable, property: Any?): Int
}
interface HasStringGetter {
    operator fun getValue(thisRef: Cacheable, property: Any?): Int
}
interface BothGetters : HasIntGetter, HasStringGetter

class Holder(val d: BothGetters) : Loggable, Cacheable {
    val v by d
}
