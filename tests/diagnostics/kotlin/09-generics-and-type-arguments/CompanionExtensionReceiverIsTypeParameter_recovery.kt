//! verdict: kotlinc 2.4.20 reject h=c7a5b469cb5126de UNRESOLVED_REFERENCE@5:13 INITIALIZER_TYPE_MISMATCH@11:20
//! tests: K09015 recovery
class Box<T> {
    companion object {
        fun T.extFun() {}
         // ^ K09015
    }
}

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
