//! verdict: kotlinc 2.4.20 accept h=7f575c2c0f01516e
//! tests: K04002 visible-private-within-class
//! expect: none
class A {
    private val secret: Int = 0

    fun read() = this.secret
}
