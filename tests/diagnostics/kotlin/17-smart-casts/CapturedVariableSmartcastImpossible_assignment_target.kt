//! expect: none
//! tests: K17005 assignment-target
// A write to a captured var is not a smart-cast read of it.
fun captured(start: String?) {
    var name: String? = start
    val clear = { name = null }
    if (name != null) {
        name = "other"
    }
    clear()
}
