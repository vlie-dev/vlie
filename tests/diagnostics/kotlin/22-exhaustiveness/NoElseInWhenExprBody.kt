fun classify(n: Int): String = when {
                            // ^^^^ K22006 subjectless-expression-body
    n > 0 -> "pos"
    n < 0 -> "neg"
}
