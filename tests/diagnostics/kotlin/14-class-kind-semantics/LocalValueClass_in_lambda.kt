fun f() {
    run {
        @JvmInline
        value class L(val v: Int) //~ K14020 in-lambda
    }
}
