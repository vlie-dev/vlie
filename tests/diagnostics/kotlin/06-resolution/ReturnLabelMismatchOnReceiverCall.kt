class Box

fun Box.each(block: () -> Unit) {}

fun f(b: Box) {
    b.each { return@map }
                // ^^^^ K06002
}
