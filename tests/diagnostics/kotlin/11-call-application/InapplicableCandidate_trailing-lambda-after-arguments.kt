//! verdict: kotlinc 2.4.20 accept h=3e77830462ce4cad
//! tests: K11003 trailing-lambda-after-arguments
//! expect: none
// A lambda after a call's parenthesized arguments is the call's last
// argument: it counts toward the arity, takes its parameter types from the
// function type it is passed for, and reads the receiver that type gives it.
fun g(a: Int, block: () -> Int): Int = block() + a

fun h(a: Int = 0, b: Int = 1, block: () -> Int): Int = block() + a + b

class Box(val size: Int) {
    fun scaled(by: Int, block: (Int) -> Int): Int = block(size * by)
    fun doubled(): Int = size * 2
}

fun measure(box: Box, block: Box.() -> Int): Int = box.block()

fun <T> pick(a: T, block: (T) -> T): T = block(a)

fun use(b: Box?): Int {
    val one = g(1) { 2 }
    val two = h(1) { 2 }
    val three = h { 3 }
    val four = Box(1).scaled(2) { it + 1 }
    val five = Box(1).scaled(2) { v -> v + 1 }
    val six = g(1, { 2 })
    val seven = b?.scaled(2) { it } ?: 0
    val eight = measure(Box(2)) { doubled() }
    val nine = g(1)
    { 9 }
    val ten = pick(1) { it + 1 }
    val eleven = pick<Int>(1) { it + 1 }
    return one + two + three + four + five + six + seven + eight + nine + ten + eleven
}
