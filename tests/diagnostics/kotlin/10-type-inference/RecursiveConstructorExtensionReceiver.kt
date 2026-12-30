//! tests: K10003 uninformed-recursive-class-type-parameter
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=c065a063ae3cd925
class Klass<T : Klass<T>>

fun <T : Klass<T>> Klass<T>.foo() {}

fun test() {
    Klass().foo()
}
