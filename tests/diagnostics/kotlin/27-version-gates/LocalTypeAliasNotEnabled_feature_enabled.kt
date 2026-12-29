//! tests: K27015 feature-enabled
//! language-version: 2.5
//! options: -Xlocal-type-aliases
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=6dcc2186639633ea
fun count(): Int {
    typealias Count = Int
    return 1
}
