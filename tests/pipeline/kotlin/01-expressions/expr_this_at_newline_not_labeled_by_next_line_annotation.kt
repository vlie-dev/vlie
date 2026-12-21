fun f() {
    val v = @[IntAnno] val Int.ext: Int
    get() = this

@[StringAnno] val String.ext: String
    get() = this
}
