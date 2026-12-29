fun interface Handler {
    fun handle()
    val name: String
     // ^^^^ K14015 val
}
