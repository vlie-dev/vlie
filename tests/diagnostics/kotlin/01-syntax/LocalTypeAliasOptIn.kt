//! options: -Xlocal-type-aliases
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=6dcc2186639633ea
fun count(): Int {
    typealias Count = Int
    return 1
}
