//! verdict: kotlinc 2.4.20 reject h=fcbd58590a20154f NO_COMPANION_OBJECT@12:25
//! tests: K06006 nested-class-static-chain
//! tests: K06009 nested-class-chain-value
//! at: K06009@12:25
class Outer {
    class Middle {
        class Leaf
    }
}

fun use(): Any {
    return Outer.Middle.Leaf
}
