//! tests: K24005 secondary-parameter
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=58f0fc4f0f26b9f6
open class Base(val n: Int)

class D : Base {
    val m = 5
    constructor(m: Int) : super(m)
}
