//! tests: K07003 subsumed-concrete-remaining-type
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=b6e346ba914769b6
// When an abstract subtype (`J`) drops its concrete supertype (`I`), inference
// selects the remaining concrete supertype (`U`) with its more specific type.
// Likewise, a concrete interface property wins over an abstract one with a
// broader type.
interface I { fun f(): Any = 1 }
abstract class J : I { abstract override fun f(): Int }
interface U { fun f(): Int = 2 }
class C : J(), I, U {
    override fun f(): Int {
        val y: Int = super.f()
        return y
    }
}

interface BroadProp { val x: Any }
interface NarrowProp { val x: Int get() = 1 }
class PropSub : BroadProp, NarrowProp {
    override val x: Int
        get() {
            val y: Int = super.x
            return y
        }
}
