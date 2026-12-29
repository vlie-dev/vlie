fun f() {
    class Local {
        @JvmInline
        value class Nested(val v: Int)
                 // ^^^^^^ K14020 in-local-class
    }
}
