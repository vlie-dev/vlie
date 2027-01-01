//! enable: K20003
//! tests: K21002 diverging-initializer
// A declaration or an assignment whose value never completes still assigns its
// local in the dead code after it, so a read there is clean and a second write
// to a `val` isn't.
fun use(value: Int) {}

fun initializer(failure: Throwable): Int {
    val x: Int = throw failure
    use(x)
 // ^ K20003
}

fun assignment(failure: Throwable): Int {
    val x: Int
    x = throw failure
    use(x)
 // ^ K20003
}

fun whenInitializer(a: Int): Int {
    val x: Int = when (a) {
        1 -> return 1
        else -> throw Exception()
    }
    use(x)
 // ^ K20003
}

fun reassigned(): Int {
    val x: Int = return 1
    x = 2
 // ^ K20003
 // ^ K21002
}
