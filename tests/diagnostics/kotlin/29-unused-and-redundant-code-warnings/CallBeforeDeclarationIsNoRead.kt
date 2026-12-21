//! enable: K29001, K29002, K29003, K29004
fun make() = 1

fun shadowed() {
    val make = make()
//      ^^^^ K29001 call-before-declaration
}

fun reassigned() {
    var h = { 1 }
//          ^^^^^ K29004 function-value-reassigned
    h = { 2 }
    h()
}
