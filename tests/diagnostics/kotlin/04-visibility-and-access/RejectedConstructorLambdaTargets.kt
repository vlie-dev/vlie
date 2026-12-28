//! verdict: kotlinc 2.4.20 reject h=cfe95cd286ed4085 INVISIBLE_REFERENCE@6:14 UNRESOLVED_REFERENCE@7:8 INVISIBLE_REFERENCE@9:15 UNRESOLVED_REFERENCE@10:11 INVISIBLE_REFERENCE@12:14 UNRESOLVED_REFERENCE@13:8
class Secret private constructor(val f: (String) -> Int)
class GenericSecret<T> private constructor(val f: (T) -> Int)
sealed class Sealed(val f: (String) -> Int)

val hidden = Secret { //~ K04002
    it.nope //~ K06004
}
val generic = GenericSecret<String> { value -> //~ K04002
    value.nope //~ K06004
}
val sealed = Sealed { //~ K14032
    it.nope //~ K06004
}
