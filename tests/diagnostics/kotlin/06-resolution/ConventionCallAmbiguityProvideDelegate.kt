//! expect: none
interface Loggable
interface Cacheable

interface ProvideA {
    operator fun provideDelegate(thisRef: Loggable, property: Any?): Loggable
}
interface ProvideB {
    operator fun provideDelegate(thisRef: Cacheable, property: Any?): Cacheable
}
interface BothProviders : ProvideA, ProvideB {
    operator fun getValue(thisRef: Any?, property: Any?): Int
}

class Holder(val d: BothProviders) : Loggable, Cacheable {
    val v by d
}
