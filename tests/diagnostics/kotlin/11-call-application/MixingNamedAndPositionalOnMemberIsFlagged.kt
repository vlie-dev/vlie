class C {
    fun f(a: Int, b: Int, c: Int) {}
    fun g() {
        f(1, b = 2, 3)
                 // ^ K11007
    }
}
