fun f() {
    fun f(x: String?): String =
    x
    ?.trim()
    ?.takeIf { it.isNotEmpty() }
    ?: "default"
}
