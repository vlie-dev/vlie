//! expect: none
class A {
    private val secret: Int = 0
}

fun use(a: A) {
    val b = a
    b.secret
}
