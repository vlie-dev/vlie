//! verdict: kotlinc 2.4.20 reject h=49c71e9eb3eeb535 UNINITIALIZED_VARIABLE@7:21
fun construct() {
    fun value(v: Int): Int = v
    class Local {
        val value: Int
        init {
            println(value)
//~^ K21001
            value = 1
        }
    }
    Local()
}
