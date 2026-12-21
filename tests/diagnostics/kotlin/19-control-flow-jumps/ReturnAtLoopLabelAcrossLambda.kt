fun c(cond: Boolean) {
    loop@ while (cond) {
        val g = { return@loop }
                     // ^^^^^ K19006
    }
}
