//! verdict: kotlinc 2.4.20 accept h=397cb125517c58d0
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 context-sensitive-resolution-ambiguity
//! expect: none
enum class E { A, B }

fun f(e: E): Int = when (e) {
    A -> 1
    B -> 2
}
