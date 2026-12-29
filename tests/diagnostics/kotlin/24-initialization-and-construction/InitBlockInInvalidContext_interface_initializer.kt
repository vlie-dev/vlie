//! tests: K24001 interface-initializer
//! tests: K24001 sibling-class
//! verdict: kotlinc 2.4.20 reject h=d93a4f098334d97a ANONYMOUS_INITIALIZER_IN_INTERFACE@5:5
interface I {
    init {} //~ K24001 interface-initializer
}
class Valid { init {} }
