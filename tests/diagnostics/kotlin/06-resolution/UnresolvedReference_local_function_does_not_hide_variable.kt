//! tests: K06004 local-function-does-not-hide-variable
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=ddaabc761b59fa48
var counter = 0

fun local(): Int {
    var total = 0
    fun total() {}
    total += 2
    total = total + 1
    return total
}

fun topLevel(): Int {
    fun counter() {}
    counter += 2
    return counter
}

fun captured(): Int {
    var seen = 0
    fun outer() {
        fun seen() {}
        seen += 1
    }
    outer()
    return seen
}

const val LIMIT = 1

class Limits {
    fun LIMIT() {}

    fun exhaustive(): Int = when (val size = 1) {
        LIMIT -> size
        else -> 0
    }

    companion object {
        const val DOUBLE: Int = LIMIT * 2
    }
}
