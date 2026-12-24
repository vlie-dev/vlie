//! expect: none
fun assignedAcrossWhenLoopExits(n: Int): Int {
    val result: Int
    do {
        when (n) {
            0, 1 -> {
                result = 1
                break
            }
            else -> {
                result = 2
                continue
            }
        }
    } while (false)
    return result
}
