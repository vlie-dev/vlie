//! verdict: kotlinc 2.4.20 accept h=18f5dd88bd800616
//! tests: K10003 infer-loop-expressions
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
