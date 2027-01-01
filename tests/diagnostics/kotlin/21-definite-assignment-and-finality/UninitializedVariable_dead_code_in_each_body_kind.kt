//! enable: K20003
//! tests: K21001 dead-code-in-each-body-kind
// Code after a jump starts from the state the jump leaves in every body a
// Kotlin file has, and in a loop whose `continue` goes to its next step.
fun use(value: Int) {}

class Initialized {
    val done: Int = 1

    init {
        val local: Int
        throw IllegalStateException()
        use(local)
 //     ^ K20003
 //         ^ K21001
    }
}

val top: Int
    get() {
        val local: Int
        return 1
        use(local)
 //     ^ K20003
 //         ^ K21001
    }

fun byDefault(a: Int = if (top > 0) { val x: Int; throw IllegalStateException(); use(x); 1 } else 2): Int = a
 //                                                                              ^ K20003
 //                                                                                  ^ K21001

fun jumpingDefault(c: Boolean, a: Int = if (c) 1 else throw IllegalStateException()): Int {
    val x: Int
    return a
    x = 1
 // ^ K20003
    x = 2
 // ^ K21002
}

fun forLoop(xs: List<Int>) {
    for (x in xs) {
        val y: Int
        continue
        use(y)
 //     ^ K20003
 //         ^ K21001
    }
}

fun doWhile(c: Boolean) {
    val y: Int
    do {
        if (c) continue
        break
        use(y)
 //     ^ K20003
 //         ^ K21001
    } while (c)
}

fun whenRange(n: Int): Int {
    val y: Int
    when (n) {
        in 1..2 -> { y = 1; return 1 }
        else -> { y = 2; return 2 }
    }
    y = 3
 // ^ K20003
 // ^ K21002
    return y
}
