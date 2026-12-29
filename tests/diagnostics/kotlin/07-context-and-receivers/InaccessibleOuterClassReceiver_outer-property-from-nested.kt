//! verdict: kotlinc 2.4.20 reject h=20e21e8e8f66851e INACCESSIBLE_OUTER_CLASS_RECEIVER@6:22
//! tests: K07004 outer-property-from-nested
class Outer {
    val o: Int = 1
    class Nested {
        val r: Int = o
                  // ^ K07004
    }
}
