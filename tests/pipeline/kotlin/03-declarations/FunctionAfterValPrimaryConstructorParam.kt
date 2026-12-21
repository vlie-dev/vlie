class Point(val x: Int, val y: Int) {
}

fun classify(n: Int): Int {
    val doubled = n * 2
    if (doubled > 10) {
        return doubled
    }
    var total = 0
    for (i in doubled..10) {
        total = total + i
    }
    return total
}
