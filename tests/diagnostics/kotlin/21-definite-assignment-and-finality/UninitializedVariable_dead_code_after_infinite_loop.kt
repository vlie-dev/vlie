//! enable: K20003
//! tests: K21001 dead-code-after-infinite-loop
// The code after a loop that never ends starts from the state the loop's
// constant condition leaves, which an assignment in the body of a `while`
// doesn't precede and one in the body of a `do`-`while` does.
fun use(value: Int) {}

fun afterWhile(): Int {
    val missing: Int
    while (true) {
        missing = 1
        return missing
    }
    use(missing)
 // ^ K20003
 //     ^ K21001
}

fun reassignedAfterWhile() {
    val x: Int
    x = 1
    while (true) {
    }
    x = 2
 // ^ K20003
 // ^ K21002
}

fun afterDoWhile(): Int {
    val x: Int
    do {
        x = 1
        return x
    } while (true)
 //          ^ K20003
    use(x)
}

fun breakKeepsItLive(c: Boolean) {
    val x: Int
    while (true) {
        if (c) {
            x = 1
            break
        }
    }
    use(x)
}
