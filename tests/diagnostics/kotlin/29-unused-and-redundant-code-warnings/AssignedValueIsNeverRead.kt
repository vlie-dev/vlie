//! options: -Wextra
fun use(value: Any?) {}

fun overwritten(): Int {
    var x = 1
    use(x)
    x = 2
 // ^ K29003 overwritten-or-unread
    x = 3
    return x
}

fun lastWrite(): Int {
    var y = 1
    use(y)
    y += 2
 // ^ K29003 overwritten-or-unread
    return 0
}

fun branches(flag: Boolean): Int {
    var z = 0
    use(z)
    if (flag) {
        z = 1
    } else {
        z = 2
    }
    return z
}

fun loop(n: Int): Int {
    var sum = 0
    var i = 0
    while (i < n) {
        sum += i
        i++
    }
    return sum
}
