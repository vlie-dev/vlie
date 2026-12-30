//! tests: K06002 implicit-lambda-label-resolves
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=41b1b5028cf82367
class Box

fun <R> run(block: () -> R): R = block()

fun Box.each(block: () -> Unit) {}

fun f(b: Box) {
    run { return@run }
    b.each { return@each }
    run outer@{ return@outer }
}
