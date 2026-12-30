//! tests: K24002 acyclic-delegation
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=c38699c4498e0ac3
class F(val x: Int) {
    constructor() : this(0)
    constructor(a: Int, b: Int) : this(a)
}
