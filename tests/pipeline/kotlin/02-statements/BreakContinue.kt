fun firstPositive(xs: List<Int>): Int {
    var result = -1
    outer@ for (x in xs) {
        if (x > 0) {
            result = x
            break@outer
        }
    }
    return result
}

fun skipNegative(xs: List<Int>): Int {
    var sum = 0
    for (x in xs) {
        if (x < 0) continue
        sum += x
    }
    return sum
}
