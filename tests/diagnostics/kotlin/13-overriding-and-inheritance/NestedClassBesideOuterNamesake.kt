//! verdict: kotlinc 2.4.20 reject h=661f8a1688bc9092 NOTHING_TO_OVERRIDE@10:9
open class Shape {
    open fun area(): Int = 0
}

class Outer {
    class Outer

    class Nested : Shape() {
        override fun radius(): Int = 1 //~ K13003 beside-outer-namesake
    }
}
