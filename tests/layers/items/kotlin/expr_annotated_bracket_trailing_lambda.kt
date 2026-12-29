fun f() {
    val v = fun bar(block: (Int) -> Int) {}
fun foo() {
    bar @Ann @[Ann] { x -> x }
    bar @Ann @[Ann] label@{ x -> x }
}
}
