//! expect: none
//! tests: K01007 other-headers
//! verdict: kotlinc 2.4.20 accept h=1e9093547dcb5c06
class A private constructor() {
    constructor(a: Int) : this()
}
val f = fun() { }
fun g(c: Boolean) {
    do { } while (c)
    try { } catch (e: Exception) { }
}
