fun f() {
    @JvmInline
    value class Local(val v: Int)
             // ^^^^^ K14020 in-function
}
