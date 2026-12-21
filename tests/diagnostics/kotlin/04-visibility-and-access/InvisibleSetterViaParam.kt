class A {
    var count: Int = 0
        private set
}

fun bump(a: A) {
    a.count = 1
   // ^^^^^ K04003
}
