//! expect: none
fun interface Runner {
    fun run()
}

class Wrapper(r: Runner) : Runner by r
