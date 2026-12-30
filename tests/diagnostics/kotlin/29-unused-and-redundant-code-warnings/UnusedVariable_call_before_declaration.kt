//! options: -Wextra
//! verdict: kotlinc 2.5.0 accept h=d49fae7da97a9b69 UNUSED_VARIABLE@6:9 VARIABLE_INITIALIZER_IS_REDUNDANT@11:13 RETURN_VALUE_NOT_USED@14:5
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
