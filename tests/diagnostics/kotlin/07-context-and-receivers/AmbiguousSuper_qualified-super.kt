//! verdict: kotlinc 2.5.0 accept h=5b5dcd5e9c863b53
//! tests: K07003 qualified-super
//! expect: none
interface A { fun f() {} }
interface B { fun f() {} }
class C : A, B {
    override fun f() { super<A>.f() }
}
