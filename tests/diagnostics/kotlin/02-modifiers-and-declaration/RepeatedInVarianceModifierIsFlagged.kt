interface Foo<T>
interface Single<in T>
interface Repeated<in in T>
//                    ^^ K02009 repeated-in-on-type-parameter

fun single(): Foo<in Int> = throw Exception()
fun repeated(): Foo<in in Int> = throw Exception()
//                     ^^ K02009 repeated-in-on-type-projection

fun local() {
    class Bzz<in in T>
//               ^^ K02009 repeated-in-on-local-class-type-parameter
}
