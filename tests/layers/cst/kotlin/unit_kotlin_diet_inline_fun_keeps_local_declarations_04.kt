//! cst: both
@Ann inline fun m(): Int {
    val x = 1
    val y by lazy { x }
    return y
}
