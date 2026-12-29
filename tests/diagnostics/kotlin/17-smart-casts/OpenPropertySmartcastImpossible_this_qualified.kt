open class C {
    open val x: String? = null
    fun f(): Int {
        if (this.x != null) {
            return this.x.length
                // ^^^^^^ K17004 this-qualified
        }
        return 0
    }
}
