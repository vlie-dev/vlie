//! tests: K13019 unresolved-supertype
class Derived(val x: Int) : Missing() { //~ K06001
    constructor() : this(0)
}
