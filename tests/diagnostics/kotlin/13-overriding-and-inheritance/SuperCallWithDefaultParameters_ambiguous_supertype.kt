//! tests: K13012 ambiguous-supertype
interface A {
    fun f(x: Int = 1) {}
}

interface B {
    fun f(x: Int = 2) {}
}

class C : A, B {
    override fun f(x: Int) {
        super.f()
           // ^ K07003
    }
}
