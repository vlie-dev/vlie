//! options: -Wextra
fun use(value: Any?) {}

fun unused() {
    val count = 1
     // ^ K29001 never-used
    var total: Int
     // ^ K29001 never-used
}

fun components(pair: Pair<Int, Int>) {
    val (first, second) = pair
             // ^ K29001 destructuring-component-unused
    use(first)
}

fun loopComponents(pairs: List<Pair<Int, Int>>): Int {
    var sum = 0
    for ((key, weight) in pairs) {
            // ^ K29001 destructuring-component-unused
        sum += key
    }
    return sum
}

fun call(block: (Int) -> Unit) {
    block(1)
}

fun insideLambda() {
    call {
        val square = it * it
         // ^ K29001 never-used
    }
}

fun shadowed() {
    val name = 1
     // ^ K29001 never-used
    run {
        val name = 2
        use(name)
    }
}
