//! tests: K13019 super-delegation
open class Root(val n: Int)

class Base(val x: Int) : Root(x) {
    constructor(x: Int, y: Int) : super(x) {
                               // ^^^^^^^^ K13019
    }
}
