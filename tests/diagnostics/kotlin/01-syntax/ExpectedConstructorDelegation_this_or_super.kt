//! expect: none
//! tests: K01017 this-or-super
open class B(a: Int)
class A : B {
    constructor(a: Int) : super(a)
    constructor() : this(1)
}
