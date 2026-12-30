//! verdict: kotlinc 2.4.20 accept h=e6f53f1c5ffff0cf
//! tests: K06004 constructor-property-ref
//! expect: none
class Point(val x: Int, val y: Int) {
    fun sum(): Int = x + y
}
