//! tests: K24004 empty-supertype-initializer
//! verdict: kotlinc 2.4.20 reject h=a6ff799b3413bf5f SUPERTYPE_INITIALIZED_WITHOUT_PRIMARY_CONSTRUCTOR@5:11
open class Base

class E : Base() {
       // ^^^^^^ K24004
    constructor(x: Int)
}
