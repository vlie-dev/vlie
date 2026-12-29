//! tests: K13019 no-primary-constructor
//! expect: none
open class Root(val n: Int)

class Base : Root {
    constructor(x: Int) : super(x)
}
