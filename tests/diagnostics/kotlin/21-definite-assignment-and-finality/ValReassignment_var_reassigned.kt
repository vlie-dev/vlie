//! tests: K21002 var-reassigned
//! expect: none
fun f(): Int {
    var x = 1
    x = 2
    return x
}
