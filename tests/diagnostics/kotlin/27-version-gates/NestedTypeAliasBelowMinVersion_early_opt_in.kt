//! tests: K27009 early-opt-in
//! language-version: 2.2
//! options: -Xnested-type-aliases
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=96b8269ef21218e5
class Box {
    typealias Id = Int
}
