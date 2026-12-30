//! verdict: kotlinc 2.4.20 accept h=7f60321a723bacf1
//! tests: K09004 variance-on-class-and-interface
//! expect: none
class Box<out T>(val value: T)

interface Source<out T> {
    fun get(): T
}

interface Sink<in T> {
    fun put(x: T)
}
