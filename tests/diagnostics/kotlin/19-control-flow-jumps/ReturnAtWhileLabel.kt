fun a(cond: Boolean) {
    loop@ while (cond) {
        return@loop
           // ^^^^^ K19006
    }
}
