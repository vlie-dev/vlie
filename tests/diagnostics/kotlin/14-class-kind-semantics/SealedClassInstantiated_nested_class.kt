class Outer {
    sealed class Nested
}

fun make() {
    Outer.Nested() //~ K14032 nested-class
}
