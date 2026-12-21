class A {
    private val secret: Int = 0
}

class B {
    fun use(a: A) = a.secret
                   // ^^^^^^ K04002
}
