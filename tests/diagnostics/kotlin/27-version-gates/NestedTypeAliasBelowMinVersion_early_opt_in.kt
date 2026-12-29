//! tests: K27009 early-opt-in
//! language-version: 2.2
//! options: -Xnested-type-aliases
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=a6780bca89ed0f17
class Box {
    typealias Id = Int
}
