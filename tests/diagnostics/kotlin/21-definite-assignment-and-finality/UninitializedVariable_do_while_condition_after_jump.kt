//! enable: K20003
//! tests: K21001 do-while-condition-after-jump
// A `do`-`while` condition after a body that jumps is dead, and starts from
// the state the jump leaves, as does the code after the loop.
fun use(value: Int) {}

fun afterReturn(): Int {
    val x: Boolean
    do {
        return 1
    } while (x)
 //          ^ K20003
 //          ^ K21001
}

fun afterBreak() {
    val x: Boolean
    do {
        break
    } while (x)
 //          ^ K20003
 //          ^ K21001
}

fun reassignedInCondition(c: Boolean): Int {
    val x: Boolean
    x = true
    do {
        return 1
    } while (if (c) { x = false; c } else x)
 //          ^ K20003
 //                   ^ K21002
}

fun afterTheLoop(c: Boolean): Int {
    val missing: Int
    val set: Int = 1
    do {
        return 1
    } while (c)
 //          ^ K20003
    use(set)
    use(missing)
 //     ^ K21001
}

fun continueKeepsTheConditionLive(c: Boolean) {
    val x: Boolean
    do {
        if (c) {
            x = false
         // ^ K21002
            continue
        }
        return
    } while (x)
}
