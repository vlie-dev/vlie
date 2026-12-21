abstract class A {
    abstract fun f()
}

class B : A() {
    override fun f() {
        super.f()
     // ^^^^^^^^^ K07005
    }
}
