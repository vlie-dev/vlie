//! verdict: kotlinc 2.4.20 reject h=704192b9cee7c66b NO_COMPANION_OBJECT@5:18
//! tests: K06009 classifier-as-expression-body
class Foo

fun get(): Any = Foo
              // ^^^ K06009
