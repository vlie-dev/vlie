class A {
    var count: Int = 0
        private set
}

class B {
    fun bump(a: A) {
        a.count = 2
       // ^^^^^ K04003
    }
}
