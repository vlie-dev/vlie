fun pick(c: Boolean): Int {
    return when {
        // ^^^^ K22006 subjectless-return
        c -> 1
    }
}
