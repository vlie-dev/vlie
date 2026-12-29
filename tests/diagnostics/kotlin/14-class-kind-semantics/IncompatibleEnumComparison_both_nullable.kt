//! tests: K14030 both-nullable
//! expect: none
enum class A { X }
enum class B { Y }

fun f(a: A?, b: B?) = a == b
