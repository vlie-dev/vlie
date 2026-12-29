//! tests: K29001 unsuppressed-sibling
//! options: -Wextra
//! verdict: kotlinc 2.4.20 accept h=b7406197e5f1a698 UNUSED_VARIABLE@7:9
fun locals() {
    @Suppress("UNUSED_VARIABLE")
    val hidden = 1
    val visible = 2
     // ^ K29001 unsuppressed-sibling
}
