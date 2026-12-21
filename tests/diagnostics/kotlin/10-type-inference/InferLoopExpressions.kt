//! expect: none
fun loopBreak(): Int {
    var i = 0
    while (true) {
        if (i > 5) break
        i++
    }
    return i
}

fun loopContinue(): Int {
    var sum = 0
    var i = 0
    while (i < 10) {
        i++
        if (i % 2 == 0) continue
        sum += i
    }
    return sum
}
