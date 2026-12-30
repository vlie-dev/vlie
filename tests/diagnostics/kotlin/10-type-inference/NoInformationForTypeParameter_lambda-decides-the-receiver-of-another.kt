//! tests: K10003 lambda-decides-the-receiver-of-another
//! verdict: kotlinc 2.5.0 reject h=a692988fd041d76a RETURN_TYPE_MISMATCH@21:36
fun <T, R> mine(receiver: T, block: T.() -> R): R = receiver.block()

fun <T, R> plain(receiver: T, block: (T) -> R): R = block(receiver)

fun blockFirst(x: String) {
    with(block = {}, receiver = { 1 })
    mine(block = { 1 }, receiver = { x })
    plain(block = {}, receiver = { 1 })
    x.length
}

fun receiverFirst(x: String) {
    with(receiver = { 1 }, block = {})
    with({ 1 }) {}
    x.length
}

fun usesTheReceiver() {
    val n: String = mine(block = { invoke() }, receiver = { 1 }) //~ K08001
    println(n)
}
