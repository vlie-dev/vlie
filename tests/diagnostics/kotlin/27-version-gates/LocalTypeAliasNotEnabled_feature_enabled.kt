//! tests: K27015 feature-enabled
//! language-version: 2.5
//! options: -Xlocal-type-aliases
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=a6b6fe0580bba5d5
fun count(): Int {
    typealias Count = Int
    return 1
}
