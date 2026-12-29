//! tests: K24005 header-member
//! verdict: kotlinc 2.4.20 reject h=ee50289f8559de35 INSTANCE_ACCESS_BEFORE_SUPER_CALL@5:28
open class Base(val n: Int)

class D(val x: Int) : Base(other) {
                        // ^^^^^ K24005
    val other = 1
}
