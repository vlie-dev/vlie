class C {
    var x: String? = null
    fun f(other: Boolean): Int {
        if (x != null && other) {
            return x.length
                // ^ K17001
        }
        return 0
    }
}
