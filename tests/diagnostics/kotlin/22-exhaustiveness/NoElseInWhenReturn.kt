fun pick(c: Boolean): Int {
    return when {
        // ^^^^ K22006
        c -> 1
    }
}
