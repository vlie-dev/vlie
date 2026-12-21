class Host {
    init {
        @JvmInline
        value class Local(val v: Int)
                 // ^^^^^ K14020
    }
}
