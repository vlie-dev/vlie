//! options: -Wextra
// A local after a supplementary character, and one with a non-ASCII name,
// each report at their name.
fun f() {
    val s = "😀"; val late = 1
//      ^ K29001 unicode-name-range
//                   ^ K29001 unicode-name-range
    val café = 2
//      ^ K29001 unicode-name-range
}
