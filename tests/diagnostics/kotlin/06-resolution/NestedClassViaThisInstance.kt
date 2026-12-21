class Outer {
    class Nested

    fun make(): Any {
        return this.Nested
            // ^^^^^^^^^^^ K06006
    }
}
