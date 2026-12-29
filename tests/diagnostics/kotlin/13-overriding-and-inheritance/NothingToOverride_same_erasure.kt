//! tests: K13003 same-erasure
//! tests: K13005 same-erasure
//! verdict: kotlinc 2.4.20 reject h=f8a8ab18e9264b37 ABSTRACT_MEMBER_NOT_IMPLEMENTED@10:1 NOTHING_TO_OVERRIDE@12:5 NOTHING_TO_OVERRIDE@22:5
// Types that erase alike on the JVM but differ in an argument are two
// signatures.
interface Sink {
    fun take(values: List<String>)
}

class Wrong : Sink {
//    ^^^^^ K13005
    override fun take(values: List<Int>) {}
//               ^^^^ K13003
}

open class Store {
    open fun put(entries: Map<String, List<String?>>) {}
    open fun <T> each(values: List<T>, value: T) {}
}

class Strict : Store() {
    override fun put(entries: Map<String, List<String>>) {}
//               ^^^ K13003
    override fun <U> each(values: List<U>, value: U) {}
}
