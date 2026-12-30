//! verdict: kotlinc 2.5.0 accept h=cdb825fb30826939
//! tests: K06007 invoke-lambda
//! expect: none
fun f(action: () -> Unit) {
    action()
}
