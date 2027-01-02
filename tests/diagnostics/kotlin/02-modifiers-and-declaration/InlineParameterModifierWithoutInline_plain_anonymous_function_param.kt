//! tests: K02029 plain-anonymous-function-param
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=2c658299c677c647
val f = fun(a: () -> Unit) {
    a()
}
