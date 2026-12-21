fun f(a: Boolean, b: Boolean) {
    val x = when {
         // ^^^^ K22006
        a -> 1
        b -> 2
    }
}
