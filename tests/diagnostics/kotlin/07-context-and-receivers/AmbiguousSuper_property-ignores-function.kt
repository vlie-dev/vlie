//! tests: K07003 property-ignores-function
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=f82bdccdd9d4558e
// A `super` property access considers only properties, ignoring same-named
// functions on other supertypes.
interface A { val size: Int get() = 1 }
interface B { fun size(): Int = 2 }
class C : A, B {
    override val size: Int get() = super.size
}
