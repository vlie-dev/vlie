open class A {
    protected val guarded: Int = 0
}

class B {
    fun use(a: A) = a.guarded
                   // ^^^^^^^ K04002
}
