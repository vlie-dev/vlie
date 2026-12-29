//! verdict: kotlinc 2.4.20 accept h=e76c57606b379219
//! tests: K10002 declared-nothing
//! expect: none
fun rethrow(e: RuntimeException): Nothing = throw e
