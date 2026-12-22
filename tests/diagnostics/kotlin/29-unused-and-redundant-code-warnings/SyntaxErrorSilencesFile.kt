//! tests: K29001 recovery-in-file
//! options: -Wextra
//! at: K01022@9:1
// A syntax error anywhere in the file can lose the reference that reads a
// local, so neither function reports one.
fun broken() {
    val unread = 1
    val x: Int =
}

fun clean() {
    val unused = 2
}
