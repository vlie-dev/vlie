//! verdict: kotlinc 2.4.20 reject h=b6bb564478de0ea2 UNEXPECTED_SAFE_CALL@9:30
//! tests: K12003 super-qualified-safe-call
open class Base {
    open val id: Int = 0
}

class Derived : Base() {
    fun f() {
        val x = super@Derived?.id
             // ^^^^^^^^^^^^^ K12003
    }
}
