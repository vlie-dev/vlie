//! expect: none
interface Greeter {
    fun greet() {}
    fun name(): String
}

class Impl : Greeter {
    override fun name(): String = "x"
}
