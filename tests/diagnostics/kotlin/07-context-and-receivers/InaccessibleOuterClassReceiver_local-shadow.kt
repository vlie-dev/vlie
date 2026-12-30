//! verdict: kotlinc 2.5.0 accept h=f1154bf1e6a9f2a8
//! tests: K07004 local-shadow
//! expect: none
class Outer {
    val o: Int = 1
    class Nested {
        fun f(o: Int): Int = o
    }
}
