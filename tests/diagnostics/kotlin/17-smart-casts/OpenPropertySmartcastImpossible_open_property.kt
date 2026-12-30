open class C {
    open val x: String? = null
    fun f(): Int {
        if (x != null) {
            return x.length
                // ^ K17004 open-property
        }
        return 0
    }
}
