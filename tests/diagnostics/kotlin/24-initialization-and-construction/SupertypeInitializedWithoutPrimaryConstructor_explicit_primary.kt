//! tests: K24004 explicit-primary
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=8e2c24744a4abe92
open class Base(val n: Int)

class D() : Base(1) {
    constructor(x: Int) : this()
}
