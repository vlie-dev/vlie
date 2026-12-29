//! options: -Wextra
//! verdict: kotlinc 2.4.20 accept h=b5dd4938bb8b50a4 UNUSED_VARIABLE@6:9 UNUSED_VARIABLE@6:23 UNUSED_VARIABLE@9:9
// A local after a supplementary character, and one with a non-ASCII name,
// each report at their name.
fun f() {
    val s = "😀"; val late = 1
//      ^ K29001 unicode-name-range
//                   ^ K29001 unicode-name-range
    val café = 2
//      ^ K29001 unicode-name-range
}
