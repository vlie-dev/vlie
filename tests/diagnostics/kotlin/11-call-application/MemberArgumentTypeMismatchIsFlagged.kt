class C {
    fun f(n: Int) {}
    fun g() {
        f("text")
     // ^^^^^^^^^ K11003
    }
}
