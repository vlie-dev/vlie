//! tests: K18002 annotated-parameter-arity
//! tests: K18004 annotated-parameter-arity
annotation class Mark(val vararg: Int)

class C {
    operator fun plus(@Mark(vararg = 1) a: Int, b: Int): C = this //~ K18002
    operator fun not(vararg: Int): C = this //~ K18002
    infix fun two(@Mark(vararg = 1) a: Int, b: Int): C = this //~ K18004
    operator fun minus(@Mark(vararg = 1) a: Int): C = this
    infix fun one(vararg: Int): C = this
}
