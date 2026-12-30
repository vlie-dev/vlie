//! tests: K07004 companion-constant
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=3f084f9ca2554eef
class Outer {
    companion object {
        const val o: Int = 1
    }
    class Nested {
        val r: Int = o
    }
}
