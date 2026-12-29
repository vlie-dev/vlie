//! expect: none
//! tests: K01017 this-or-super
//! verdict: kotlinc 2.4.20 accept h=aab4b9322b99e3b9
open class B(a: Int)
class A : B {
    constructor(a: Int) : super(a)
    constructor() : this(1)
}
