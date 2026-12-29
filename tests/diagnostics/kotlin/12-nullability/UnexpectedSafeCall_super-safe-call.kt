//! verdict: kotlinc 2.4.20 reject h=daeda8fd2835934f UNEXPECTED_SAFE_CALL@9:22
//! tests: K12003 super-safe-call
open class Base {
    open val id: Int = 0
}

class Derived : Base() {
    fun f() {
        val x = super?.id
             // ^^^^^ K12003
    }
}
