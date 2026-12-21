class C {
    fun boom(e: RuntimeException) = throw e
                               // ^^^^^^^^^ K10002
}
