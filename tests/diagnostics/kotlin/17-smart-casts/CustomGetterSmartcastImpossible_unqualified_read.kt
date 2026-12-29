class C {
    val x: String?
        get() = null
    fun f(): Int {
        if (x != null) {
            return x.length
                // ^ K17002 unqualified-read
        }
        return 0
    }
}
