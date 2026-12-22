//! options: -Wextra
fun writeOnly(): () -> Unit {
    var x = 0
//      ^ K29002 assigned-never-read
    return { x = 1 }
//           ^ K29003 lambda-write-of-unread-local
}
