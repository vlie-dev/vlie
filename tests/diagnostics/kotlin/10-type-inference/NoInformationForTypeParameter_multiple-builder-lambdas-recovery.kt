//! verdict: kotlinc 2.4.20 reject h=80d0c82a87661f2f CANNOT_INFER_PARAMETER_TYPE@16:13 INITIALIZER_TYPE_MISMATCH@21:20
//! tests: K10003 multiple-builder-lambdas-recovery
// Supported K2 builder inference uses the ordinary constraint solver.
class Box<T> {
    fun set(item: T) {}
}

fun <T> build(first: Box<T>.() -> Unit, second: Box<T>.() -> Unit): Box<T> {
    val b = Box<T>()
    b.first()
    b.second()
    return b
}

fun use() {
    val x = build({ }, { })
         // ^^^^^^^^^^^^^^^ K10003
}

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
