enum class A { X }
enum class B { Y }

fun f(a: A?, b: B) = a == b //~ K14030 one-nullable
