//! tests: K19009 binary-inline-lambda
//! verdict: kotlinc 2.4.20 accept h=c36025bf13eb7092
//! expect: none
fun <T> nonLocal(map: Map<String, T>): T? = map.getOrElse("a") {
    if (map.containsKey("b")) return map["b"]
    return null
}
