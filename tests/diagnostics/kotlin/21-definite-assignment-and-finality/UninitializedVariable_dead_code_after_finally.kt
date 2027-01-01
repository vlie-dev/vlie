//! enable: K20003
//! tests: K21001 dead-code-after-finally
// When control enters a `try` and no path completes into its `finally`, kotlinc
// checks the code after it from no facts. Any other `finally` passes on the
// state that enters it.
fun use(value: Int) {}

fun nothingCompletes(): Int {
    val x: Int
    try {
        return 1
    } finally {
        use(1)
    }
    use(x)
 // ^ K20003
}

fun assignedInFinally(): Int {
    val x: Int
    try {
        return 1
    } finally {
        x = 1
    }
    x = 2
 // ^ K20003
}

fun finallyJumps(): Int {
    val x: Int
    try {
        use(1)
    } finally {
        return 1
    }
    use(x)
 // ^ K20003
 //     ^ K21001
}

fun deadTry(): Int {
    val x: Int
    return 1
    try {
 // ^ K20003
        return 2
    } finally {
        use(2)
    }
    use(x)
 //     ^ K21001
}

fun everyPathJumps(): Int {
    val x: Int
    try {
        x = 1
        return 1
    } catch (e: Exception) {
        return 2
    }
    use(x)
 // ^ K20003
 //     ^ K21001
}
