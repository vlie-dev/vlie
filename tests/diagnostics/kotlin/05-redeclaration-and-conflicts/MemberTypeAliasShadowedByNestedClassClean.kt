//! expect: none
//! tests: K05001 shadowed-typealias-in-class
//! verdict: kotlinc 2.4.20 accept h=f689aea4cb02e7b8
typealias Tag = Int

class Outer {
    class Tag

    val Int.unit: Long get() = 1L
    val Tag.unit: Long get() = 2L
}
