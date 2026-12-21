//! expect: none
interface Named {
    fun name(): String
}

class Wrapper(n: Named) : Named by n
