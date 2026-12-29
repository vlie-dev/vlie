//! tests: K13011 object-literal
interface Sink {
    fun put(x: Int)
}

val sink = object : Sink {
    override fun put(x: Int = 1) {} //~ K13011 object-literal
}
