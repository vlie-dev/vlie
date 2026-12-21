//! enable: K29001, K29002, K29003, K29004
fun writeOnly(): () -> Unit {
    var x = 0
//      ^ K29002 assigned-never-read
    return { x = 1 }
//           ^ K29003 lambda-write-of-unread-local
}
