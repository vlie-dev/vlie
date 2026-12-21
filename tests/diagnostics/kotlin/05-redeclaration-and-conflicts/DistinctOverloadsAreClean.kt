//! expect: none
class A
class B

fun ok(x: A) {}

fun ok(x: B) {}

fun ok(x: A, y: B) {}

fun ok(x: A?) {}

fun A.ext() {}

fun B.ext() {}
