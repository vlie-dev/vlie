//! tests: K14016 concrete-generic-method
//! expect: none
fun interface Transform {
    fun run()
    fun <T> keep(x: T): T = x
}
