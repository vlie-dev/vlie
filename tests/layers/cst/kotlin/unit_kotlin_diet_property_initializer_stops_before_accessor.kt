//! cst: both
class C {
    var x: Int = compute()
        get() = field + 1
        set(v) { field = v }
    val y = 1
}
