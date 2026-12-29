//! tests: K24003 class-super
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=b070caa97db44392
open class Base(val n: Int)

class Derived : Base {
    constructor() : super(1)
}
