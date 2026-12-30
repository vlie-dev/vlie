//! expect: none
//! tests: K01008 closed-angle-brackets
//! verdict: kotlinc 2.5.0 accept h=bfb70745cf28eed5
class A<T, U : List<T>>
val a: Map<String, List<Int>>? = null
val b: List<Int>
    = listOf()
