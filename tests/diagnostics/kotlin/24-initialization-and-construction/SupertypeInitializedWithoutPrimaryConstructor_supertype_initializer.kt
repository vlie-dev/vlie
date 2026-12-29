//! tests: K24004 supertype-initializer
//! tests: K24004 report-once
//! verdict: kotlinc 2.4.20 reject h=0bcd0d5c16ac998f CONFLICTING_OVERLOADS@6:7 SUPERTYPE_INITIALIZED_WITHOUT_PRIMARY_CONSTRUCTOR@6:11 CONFLICTING_OVERLOADS@8:5
open class Base(val n: Int)

class D : Base(1) {
       // ^^^^^^^ K24004
    constructor() : super(2)
}
