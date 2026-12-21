abstract class C {
    abstract val x: String?
    fun f(): Int {
        if (x != null) {
            return x.length
                // ^ K17004
        }
        return 0
    }
}
