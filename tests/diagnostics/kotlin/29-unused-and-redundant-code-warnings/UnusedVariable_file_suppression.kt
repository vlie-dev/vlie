//! options: -Wextra
//! tests: K29001 file-suppression
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=befda41040e78362
@file:Suppress("UNUSED_VARIABLE")

fun first() {
    val count = 1
}

fun second() {
    val total = 2
}
