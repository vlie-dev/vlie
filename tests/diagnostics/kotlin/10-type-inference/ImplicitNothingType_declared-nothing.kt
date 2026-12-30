//! verdict: kotlinc 2.5.0 accept h=e76c57606b379219
//! tests: K10002 declared-nothing
//! expect: none
fun rethrow(e: RuntimeException): Nothing = throw e
