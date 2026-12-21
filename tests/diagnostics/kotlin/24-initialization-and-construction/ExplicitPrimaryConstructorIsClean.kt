//! expect: none
open class Base(val n: Int)

class D() : Base(1) {
    constructor(x: Int) : this()
}
