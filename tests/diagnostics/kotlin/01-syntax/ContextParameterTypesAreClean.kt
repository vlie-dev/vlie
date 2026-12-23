//! expect: none
//! verdict: kotlinc 2.4.20 accept h=d6e2a8e4974a9d0b
class Scope<T>(val value: T)

context(scope: Scope<List<Int>>, builder: java.lang.StringBuilder)
fun render(): Int = scope.value.size + builder.length

val block: (context(Scope<Int>, java.lang.StringBuilder) (Int) -> Int)? = null
