class Foo

fun f() {
    throw Foo()
       // ^^^^^ K23001 user-class
}
