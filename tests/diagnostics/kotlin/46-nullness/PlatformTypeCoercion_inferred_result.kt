//! tests: K46001 inferred-result
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=f4ae1b4fd689d064
fun inferred() = System.getProperty("user.name")
fun local() { val key = System.getProperty("user.name"); println(key) }
