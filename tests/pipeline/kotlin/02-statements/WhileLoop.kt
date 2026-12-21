fun sumPositive(xs: List<Int>): Int {
    var s = 0
    var i = 0
    while (i < xs.size) {
        s += xs[i]
        i++
    }
    return s
}

fun digitCount(n: Int): Int {
    var count = 0
    var x = n
    do {
        count++
        x /= 10
    } while (x > 0)
    return count
}
