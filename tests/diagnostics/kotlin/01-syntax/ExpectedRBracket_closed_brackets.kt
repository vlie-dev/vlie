//! expect: none
//! tests: K01002 closed-brackets
//! verdict: kotlinc 2.4.20 accept h=4664908e7662a07b
annotation class A(val v: IntArray)
@A([1, 2])
fun f(a: IntArray) {
    val b = a[0
    ]
}
