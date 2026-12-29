//! tests: K46001 inferred-result
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=f4ae1b4fd689d064
fun inferred() = System.getProperty("user.name")
fun local() { val key = System.getProperty("user.name"); println(key) }
