class A {
    operator fun foo() = 1
    operator fun bar() = 1
}

class C {
    operator fun iterator(): Iterator<Int> = null!!
}
