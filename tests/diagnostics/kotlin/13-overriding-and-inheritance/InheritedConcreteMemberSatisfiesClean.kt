//! expect: none
interface Runner {
    fun run()
}

open class BaseRunner {
    fun run() {}
}

class DerivedRunner : BaseRunner(), Runner
