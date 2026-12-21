class C {
    fun f(vararg n: Int) {}
    fun g(xs: IntArray?) {
        f(*xs)
        // ^^ K11009
    }
}
