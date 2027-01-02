//! tests: K09006 callable-parameter-bounds
//! verdict: kotlinc 2.5.0 reject h=ca02e2fae6e4e690 UPPER_BOUND_VIOLATED@7:35 UPPER_BOUND_VIOLATED@11:43 UPPER_BOUND_VIOLATED@17:30 UPPER_BOUND_VIOLATED@23:37 UPPER_BOUND_VIOLATED@24:25
class T
class Num<T : Number>

val <T : Number> T.good: Num<T> get() = TODO()
val <T : CharSequence> T.bad: Num<T> get() = TODO() //~ K09006

fun <T : Number> outer() {
    fun <T : Number> valid(x: Num<T>) {}
    fun <T : CharSequence> invalid(x: Num<T>) {} //~ K09006
}
fun <A : Number> outerValid() {
    fun <B : A> local(x: Num<B>) {}
}
fun <A : CharSequence> outerInvalid() {
    fun <B : A> local(x: Num<B>) {} //~ K09006
}

typealias Alias<T> = Num<T>
typealias Nested<T> = List<Num<T>>
typealias Deferred<T> = Num<List<T>>
typealias Concrete<T> = Pair<T, Num<String>> //~ K09006
typealias Invalid = Num<String> //~ K09006
