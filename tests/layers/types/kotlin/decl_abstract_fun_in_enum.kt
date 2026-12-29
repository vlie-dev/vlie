enum class A {
    ENTRY {
        override fun t() = "OK"
    };
    abstract fun t(): String
}
