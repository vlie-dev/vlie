//! verdict: kotlinc 2.4.20 accept h=4f882b7b45372b23
//! tests: K01009 name-not-required
//! expect: none
class First {
    companion object {
        val inner = 1
    }
}
class Second {
    private companion object
}
val literal = object {
    val inner = 1
}
val anonymous = fun(x: Int): Int = x
