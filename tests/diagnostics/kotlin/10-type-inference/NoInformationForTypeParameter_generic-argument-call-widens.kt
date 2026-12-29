//! tests: K10003 generic-argument-call-widens
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=2c298757a6713e36
// A generic call given as an argument is inferred with the call around it, so
// `T` of `list` becomes a supertype of `String` and `Int`.
fun <R> same(r: R, t: MutableList<R>): R = r
fun <T> list(value: T): MutableList<T> = mutableListOf(value)
fun test() {
    val source = same(11, list("72"))
    val library = same(11, mutableListOf("72"))
}
