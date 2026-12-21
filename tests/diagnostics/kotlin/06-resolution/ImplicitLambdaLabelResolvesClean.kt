//! expect: none
class Box

fun <R> run(block: () -> R): R = block()

fun Box.each(block: () -> Unit) {}

fun f(b: Box) {
    run { return@run }
    b.each { return@each }
    outer@ run { return@outer }
}
