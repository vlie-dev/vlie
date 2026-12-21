class C {
    var x: String? = null
    fun f(): Int {
        if (x != null) {
            return x.length
                // ^ K17001
        }
        return 0
    }
}
