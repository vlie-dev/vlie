//! tests: K04002 rejected-constructor-lambda-targets
//! verdict: kotlinc 2.4.20 reject h=cfe95cd286ed4085 INVISIBLE_REFERENCE@7:14 UNRESOLVED_REFERENCE@8:8 INVISIBLE_REFERENCE@10:15 UNRESOLVED_REFERENCE@11:11 INVISIBLE_REFERENCE@13:14 UNRESOLVED_REFERENCE@14:8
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
