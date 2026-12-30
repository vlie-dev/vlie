//! language-version: 2.1
//! kotlin-compiler: 2.1.21
//! tests: K21001 read
//! verdict: kotlinc 2.1.21 reject h=3486b67eb8167c44 UNINITIALIZED_VARIABLE@33:12 UNINITIALIZED_VARIABLE@38:13
// This compiler takes no call of a local for a read of it.
class Operation {
    operator fun invoke(): Int = 1
}

fun called(): Int {
    val block: () -> Int
    return block()
}

fun withReceiver(): Int {
    val block: String.() -> Int
    return "".block()
}

fun operator(): Int {
    val operation: Operation
    return operation()
}

fun assignedSometimes(condition: Boolean): Int {
    val block: () -> Int
    if (condition) block = { 1 }
    return block()
}

fun member(): Int {
    val block: () -> Int
    return block.invoke() //~ K21001 read
}

fun read() {
    val block: () -> Int
    println(block) //~ K21001 read
}
