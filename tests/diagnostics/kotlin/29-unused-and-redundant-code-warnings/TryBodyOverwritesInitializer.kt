//! options: -Wextra
fun overwritten(): Int {
    try {
        var x = 0
//              ^ K29004 try-body-overwrite
        x = 1
        return x
    } finally {
    }
}
