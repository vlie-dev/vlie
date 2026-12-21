//! expect: none
fun interface Runner {
    fun run(times: Int)
    fun runTwice(times: Int = 2) {}
}
