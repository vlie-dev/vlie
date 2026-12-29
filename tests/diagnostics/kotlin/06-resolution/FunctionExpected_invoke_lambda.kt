//! verdict: kotlinc 2.4.20 accept h=cdb825fb30826939
//! tests: K06007 invoke-lambda
//! expect: none
fun f(action: () -> Unit) {
    action()
}
