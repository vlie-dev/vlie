//! tests: K19006 lambda-label
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=ff3b160a6babcf29 UNUSED_LAMBDA_EXPRESSION@5:9
fun d() {
    lam@{ return@lam }
}
