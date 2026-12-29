//! tests: K13005 default-method
//! expect: none
interface Greeter {
    fun greet() {}
    fun name(): String
}

class Impl : Greeter {
    override fun name(): String = "x"
}
