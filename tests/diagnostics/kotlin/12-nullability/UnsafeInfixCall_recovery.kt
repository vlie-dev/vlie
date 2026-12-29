//! verdict: kotlinc 2.4.20 reject h=9e9ebfdf60b5c426 UNSAFE_INFIX_CALL@5:20 INITIALIZER_TYPE_MISMATCH@9:20
//! tests: K12008 recovery
infix fun Int.to2(n: Int): Int = n

fun f(x: Int?) = x to2 1
              // ^ K12008

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
