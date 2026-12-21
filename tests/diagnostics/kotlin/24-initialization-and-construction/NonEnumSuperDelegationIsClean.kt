//! expect: none
open class Base(val n: Int)

class Derived : Base {
    constructor() : super(1)
}
