//! verdict: kotlinc 2.4.20 accept h=cb50439391a6bfcc
//! tests: K06004 context-param-ref
//! expect: none
context(a: String)
fun greet(): String = a
