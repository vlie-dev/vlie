//! verdict: kotlinc 2.4.20 reject h=cc6fa0f553cb021a UNSAFE_CALL@16:17
fun assertedBeforeBreak(value: String?, repeat: Boolean): Int {
    do {
        value!!
        if (repeat) continue
        break
    } while (true)
    return value.length
}

fun breakBeforeAssertion(value: String?, stop: Boolean): Int {
    do {
        if (stop) break
        value!!
    } while (false)
    return value.length //~ K12004 break-before-assertion
}
