//! tests: K24002 three-constructor-cycle
//! tests: K24002 report-once
//! verdict: kotlinc 2.4.20 reject h=d2e795ed8d6760e2 CYCLIC_CONSTRUCTOR_DELEGATION_CALL@5:21 CYCLIC_CONSTRUCTOR_DELEGATION_CALL@7:27 CYCLIC_CONSTRUCTOR_DELEGATION_CALL@9:35
class E {
    constructor() : this(1)
                 // ^^^^^^^ K24002
    constructor(a: Int) : this(1, 2)
                       // ^^^^^^^^^^ K24002
    constructor(a: Int, b: Int) : this()
                               // ^^^^^^ K24002
}
