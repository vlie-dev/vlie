class A {
    private val secret: Int = 0
}

fun use(a: A) = a.secret
               // ^^^^^^ K04002
