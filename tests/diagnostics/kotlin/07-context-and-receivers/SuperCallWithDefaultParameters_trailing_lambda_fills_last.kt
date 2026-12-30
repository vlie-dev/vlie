//! tests: K13012 trailing-lambda-fills-last
//! verdict: kotlinc 2.4.20 accept h=6bdaca7d95f3cc08
//! expect: none
//! tests: K07005 concrete-member-trailing-lambda
open class Base { open fun f(x: Int, block: () -> Unit = {}) {} }
class D : Base() {
    fun run() {
        super.f(1) {}
    }
}
