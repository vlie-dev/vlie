//! tests: K29001 recovery-in-file
//! enable: K29001, K29002, K29003, K29004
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
