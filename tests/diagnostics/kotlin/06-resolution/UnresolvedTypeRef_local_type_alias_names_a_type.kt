//! tests: K06001 local-type-alias-names-a-type
//! options: -Xlocal-type-aliases
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=56330d38161b6817
fun count(): Int {
    typealias Count = Int
    val one: Count = 1
    return one
}
