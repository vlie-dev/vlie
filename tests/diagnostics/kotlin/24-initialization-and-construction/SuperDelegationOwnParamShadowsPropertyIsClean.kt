//! expect: none
open class Base(val n: Int)

class D : Base {
    val m = 5
    constructor(m: Int) : super(m)
}
