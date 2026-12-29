//! tests: K24005 secondary-member
//! tests: K24005 report-once
//! verdict: kotlinc 2.4.20 reject h=3d855c2a9f789c9a INSTANCE_ACCESS_BEFORE_SUPER_CALL@8:27
open class Base(val n: Int)

class D : Base {
    val m = 5
    constructor() : super(m)
                       // ^ K24005
}
