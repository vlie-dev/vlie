//! tests: K24002 two-constructor-cycle
//! verdict: kotlinc 2.4.20 reject h=ed00ba504ac4aa50 CYCLIC_CONSTRUCTOR_DELEGATION_CALL@4:21 CYCLIC_CONSTRUCTOR_DELEGATION_CALL@6:27
class C {
    constructor() : this(1)
                 // ^^^^^^^ K24002
    constructor(n: Int) : this()
                       // ^^^^^^ K24002
}
