//! options: -Wextra
fun locals() {
    @Suppress("UNUSED_VARIABLE")
    val hidden = 1
    val visible = 2
     // ^ K29001 unsuppressed-sibling
}
