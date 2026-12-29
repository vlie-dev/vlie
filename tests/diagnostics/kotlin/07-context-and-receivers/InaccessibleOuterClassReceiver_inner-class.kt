//! verdict: kotlinc 2.4.20 accept h=98fd0745d21c625b
//! tests: K07004 inner-class
//! expect: none
class Outer {
    val o: Int = 1
    inner class Nested {
        val r: Int = o
    }
}
