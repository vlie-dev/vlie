//! tests: K14015 getter
//! expect: none
fun interface Handler {
    fun handle()
    val name: String
        get() = "h"
}
