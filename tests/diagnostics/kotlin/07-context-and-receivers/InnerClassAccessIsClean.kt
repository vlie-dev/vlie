//! expect: none
class Outer {
    val o: Int = 1
    inner class Nested {
        val r: Int = o
    }
}
