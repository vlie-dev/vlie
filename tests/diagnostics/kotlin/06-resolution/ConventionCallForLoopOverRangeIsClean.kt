//! expect: none
fun sumRange(): Int {
    var total = 0
    for (i in 1..10) {
        total += i
    }
    return total
}
