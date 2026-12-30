//! language-version: 2.2
//! kotlin-compiler: 2.2.21
//! expect: none
//! verdict: kotlinc 2.2.21 accept h=584e2230340f1008
fun parameter(value: String??) {}
fun parenthesized(value: (String?)?) {}
fun String??.receiver() {}
val nested: List<String??> = listOf()
fun cast(value: Any) = value as? String??
