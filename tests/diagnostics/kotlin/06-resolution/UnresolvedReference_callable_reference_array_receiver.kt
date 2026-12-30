//! verdict: kotlinc 2.5.0 accept h=18f069c561daada0
//! tests: K06004 callable-reference-array-receiver
//! expect: none
fun reference(values: Array<String>) = values::get
