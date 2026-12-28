//! verdict: kotlinc 2.4.20 reject h=d4b251b3916275b0 UNSAFE_CALL@14:17
fun assertedBeforeCondition(value: String?, stop: Boolean, repeat: Boolean): Int {
    do {
        value!!
        if (stop) break
    } while (repeat)
    return value.length
}

fun possiblyEmptyLoop(value: String?, repeat: Boolean): Int {
    while (repeat) {
        value!!
    }
    return value.length //~ K12004 empty-loop
}
