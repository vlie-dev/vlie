//! verdict: kotlinc 2.4.20 reject h=90821df5eae039df ABSTRACT_SUPER_CALL@13:18
//! tests: K07005 qualified-abstract-member
interface A {
    fun f()
}

interface B {
    fun f() {}
}

class C : A, B {
    override fun f() {
        super<A>.f()
     // ^^^^^^^^^^^^ K07005
    }
}
