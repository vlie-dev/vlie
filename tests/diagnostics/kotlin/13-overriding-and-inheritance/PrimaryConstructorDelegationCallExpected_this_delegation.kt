//! tests: K13019 this-delegation
//! expect: none
class Base(val x: Int) {
    constructor(x: Int, y: Int) : this(x) {
    }
}
