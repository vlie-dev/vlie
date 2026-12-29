//! verdict: kotlinc 2.4.20 reject h=335b49771b9de9e0 REPEATED_MODIFIER@4:23 REPEATED_MODIFIER@8:24 REPEATED_MODIFIER@13:18
interface Foo<T>
interface Single<in T>
interface Repeated<in in T>
//                    ^^ K02009 repeated-in-on-type-parameter

fun single(): Foo<in Int> = throw Exception()
fun repeated(): Foo<in in Int> = throw Exception()
//                     ^^ K02009 repeated-in-on-type-projection

fun local() {
    class Accepted<in T>
    class Bzz<in in T>
//               ^^ K02009 repeated-in-on-local-class-type-parameter
}
