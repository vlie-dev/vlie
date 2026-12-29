//! verdict: kotlinc 2.4.20 reject h=5bc55ee1240b5475 UNEXPECTED_SAFE_CALL@9:22 INITIALIZER_TYPE_MISMATCH@15:20
//! tests: K12003 recovery
open class Base {
    open val id: Int = 0
}

class Derived : Base() {
    fun f() {
        val x = super?.id
             // ^^^^^ K12003
    }
}

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
