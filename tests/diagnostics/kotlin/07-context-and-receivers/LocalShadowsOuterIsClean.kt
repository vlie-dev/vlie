//! expect: none
class Outer {
    val o: Int = 1
    class Nested {
        fun f(o: Int): Int = o
    }
}
