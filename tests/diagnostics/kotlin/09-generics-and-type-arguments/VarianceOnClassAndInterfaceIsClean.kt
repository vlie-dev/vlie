//! expect: none
class Box<out T>(val value: T)

interface Source<out T> {
    fun get(): T
}

interface Sink<in T> {
    fun put(x: T)
}
