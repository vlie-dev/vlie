fun b(cond: Boolean) {
    outer@ while (cond) {
        while (cond) {
            return@outer
               // ^^^^^^ K19006
        }
    }
}
