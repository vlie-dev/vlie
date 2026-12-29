//! verdict: kotlinc 2.4.20 reject h=dd8ec9a3d8dd0858 UNSAFE_CALL@3:32 INITIALIZER_TYPE_MISMATCH@7:20
//! tests: K12004 recovery
fun length(s: String?): Int = s.length
                           // ^ K12004

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
