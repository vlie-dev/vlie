class C {
    val x: String?
        get() = null
    fun f(): Int {
        if (this.x != null) {
            return this.x.length
                // ^^^^^^ K17002
        }
        return 0
    }
}
