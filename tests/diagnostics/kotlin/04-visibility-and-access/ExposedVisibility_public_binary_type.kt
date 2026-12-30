//! verdict: kotlinc 2.5.0 accept h=5a1eba9a1b0552b3
//! tests: K04001 public-binary-type
//! expect: none
fun identity(value: java.time.Instant): java.time.Instant = value
