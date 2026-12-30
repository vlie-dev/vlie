fun classify(n: Int): String = when {
                            // ^^^^ K22006 expression-body
    n > 0 -> "pos"
    n < 0 -> "neg"
}
