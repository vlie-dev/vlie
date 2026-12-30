//! verdict: kotlinc 2.4.20 accept h=e21e94bc00e196c9
//! tests: K12012 suppressed
//! expect: none
@Suppress("REDUNDANT_NULLABLE")
fun f(x: String??) {}
