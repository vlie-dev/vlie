//! expect: none
//! tests: K01002 closed-brackets
annotation class A(val v: IntArray)
@A([1, 2])
fun f(a: IntArray) {
    val b = a[0
    ]
}
