//! cst: both
val a by lazy {
    compute()
}
var b: Int by Delegates.observable(0) { _, _, _ -> }
    private set
