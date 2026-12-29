enum class A {
    X {
        override val test: String
            get() = "OK"
    };
    abstract val test: String
}
