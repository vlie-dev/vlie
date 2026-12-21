//! expect: none
class Outer {
    companion object {
        const val o: Int = 1
    }
    class Nested {
        val r: Int = o
    }
}
