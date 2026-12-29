//! tests: K24002 self-delegation
//! verdict: kotlinc 2.4.20 reject h=364ddd640dc08dc8 CYCLIC_CONSTRUCTOR_DELEGATION_CALL@4:35
class D {
    constructor(a: Int, b: Int) : this(1, 2)
                               // ^^^^^^^^^^ K24002
}
