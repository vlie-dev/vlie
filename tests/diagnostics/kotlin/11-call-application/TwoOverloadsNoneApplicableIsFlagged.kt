class C {
    fun f(n: Int) {}
    fun f(n: Int, m: Int) {}
    fun g() {
        f("text")
     // ^^^^^^^^^ K11003
    }
}
