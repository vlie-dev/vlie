class Failure : Throwable() {
    fun source(): Throwable {
        if (cause != null) {
            return cause
                // ^^^^^ K17007 binary-val
        }
        return this
    }
}
