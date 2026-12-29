//! verdict: kotlinc 2.4.20 reject h=f2901636b3c76d27 DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH@9:23 DELEGATE_SPECIAL_FUNCTION_RETURN_TYPE_MISMATCH@15:23
//! tests: K16017 mismatched-result
//! tests: K16017 subtype-result
//! tests: K16015 analysis-continues
//! tests: K16017 analysis-continues
object Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
}

class Holder {
    val same: Int by Cell
    val wider: Any by Cell
    val other: String by Cell
                      // ^^^^ K16017
}

fun local() {
    val same: Int by Cell
    val other: String by Cell
                      // ^^^^ K16015
}
