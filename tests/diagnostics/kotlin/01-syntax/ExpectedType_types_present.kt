//! expect: none
//! tests: K01010 types-present
//! verdict: kotlinc 2.4.20 accept h=5b0fa67f0734f30d
class A(val a: Int)
val b: Int = 1
fun f(c: Int): Int {
    val d: Int = c
    return d
}
