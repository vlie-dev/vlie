class Failure : Throwable() {
    fun source(): Throwable {
        if (this.cause != null) {
            return this.cause
                // ^^^^^^^^^^ K17007 inherited-this-qualified
        }
        return this
    }
}
