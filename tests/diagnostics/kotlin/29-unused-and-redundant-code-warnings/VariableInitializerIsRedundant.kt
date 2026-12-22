//! options: -Wextra
fun redundant(flag: Boolean): Int {
    var x = 0
         // ^ K29004 overwritten-before-read
    if (flag) {
        x = 1
    } else {
        x = 2
    }
    return x
}

fun readOnOnePath(flag: Boolean): Int {
    var y = 0
    if (flag) {
        y = 1
    }
    return y
}
