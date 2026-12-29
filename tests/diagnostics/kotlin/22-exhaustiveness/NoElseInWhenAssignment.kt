fun f(a: Boolean, b: Boolean) {
    val x = when {
         // ^^^^ K22006 subjectless-assignment
        a -> 1
        b -> 2
    }
}
