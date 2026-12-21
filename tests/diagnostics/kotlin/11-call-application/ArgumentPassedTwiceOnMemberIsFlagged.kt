class C {
    fun f(a: Int, b: Int) {}
    fun g() {
        f(b = 1, b = 2)
                  // ^ K11005
    }
}
