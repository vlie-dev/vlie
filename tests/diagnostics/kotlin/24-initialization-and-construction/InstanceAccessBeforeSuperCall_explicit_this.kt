//! tests: K24005 explicit-this
//! verdict: kotlinc 2.4.20 reject h=849edd17b9b6f42e INSTANCE_ACCESS_BEFORE_SUPER_CALL@7:27
open class Base(val n: Int)

class D : Base {
    val m = 5
    constructor() : super(this.m)
                            // ^ K24005
}
