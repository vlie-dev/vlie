//! tests: K21001 loop-exit-assigns
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=3d87d51d71d66e3e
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
