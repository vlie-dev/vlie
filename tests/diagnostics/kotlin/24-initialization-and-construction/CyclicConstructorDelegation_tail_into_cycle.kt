//! tests: K24002 tail-enters-cycle
class Chain {
    constructor(a: Int, b: Int) : this(1) //~ K24002
    constructor() : this(1) //~ K24002
    constructor(a: Int) : this() //~ K24002
    constructor(a: Int, b: Int, c: Int) : this(1, 2) //~ K24002
}
