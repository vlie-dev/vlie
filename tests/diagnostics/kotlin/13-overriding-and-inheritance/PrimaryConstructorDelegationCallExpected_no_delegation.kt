//! tests: K13019 no-delegation
class Base(val x: Int) {
    constructor(x: Int, y: Int) {
 // ^^^^^^^^^^^ K13019
    }
}
