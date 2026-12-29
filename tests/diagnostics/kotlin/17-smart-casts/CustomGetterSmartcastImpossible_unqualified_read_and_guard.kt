class C {
    val x: String?
        get() = null
    fun f(other: Boolean): Int {
        if (x != null && other) {
            return x.length
                // ^ K17002 unqualified-read
        }
        return 0
    }
}
