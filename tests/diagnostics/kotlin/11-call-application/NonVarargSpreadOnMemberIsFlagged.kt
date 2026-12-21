class C {
    fun f(n: Int) {}
    fun g(xs: IntArray) {
        f(*xs)
       // ^^^ K11008
    }
}
