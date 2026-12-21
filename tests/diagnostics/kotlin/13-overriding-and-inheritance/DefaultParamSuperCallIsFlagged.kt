open class A {
    open fun f(x: Int = 5) {}
}

class B : A() {
    override fun f(x: Int) {
        super.f()
           // ^ K13012
    }
}
