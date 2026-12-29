class C {
    var x: String? = null
    fun f(): Int {
        if (this.x != null) {
            return this.x.length
                // ^^^^^^ K17001 this-qualified
        }
        return 0
    }
}
