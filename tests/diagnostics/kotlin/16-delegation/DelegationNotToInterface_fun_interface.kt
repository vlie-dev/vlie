//! expect: none
//! tests: K16001 fun-interface
fun interface Runner {
    fun run()
}

class Wrapper(r: Runner) : Runner by r
