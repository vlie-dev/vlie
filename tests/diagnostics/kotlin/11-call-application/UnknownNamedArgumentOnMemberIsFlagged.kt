class C {
    fun f(a: Int) {}
    fun g() {
        f(c = 1)
           // ^ K11004
    }
}
