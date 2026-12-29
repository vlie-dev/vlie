//! tests: K24005 secondary-function
//! verdict: kotlinc 2.4.20 reject h=55053b45abdb39eb INSTANCE_ACCESS_BEFORE_SUPER_CALL@6:27
open class Base(val n: Int)

class D : Base {
    constructor() : super(value())
                       // ^^^^^ K24005

    fun value(): Int = 1
}
