class Reader
class Writer

fun use(r: Reader?) {}
fun use(w: Writer?) {}

fun call() {
    use(null)
 // ^^^^^^^^^ K06008
}
