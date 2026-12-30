fun pick(c: Boolean): Int {
    return when {
        // ^^^^ K22006 return-value
        c -> 1
    }
}
