fun interface Runner {
    fun run(times: Int = 1)
         // ^^^^^ K14017 abstract-method
}
