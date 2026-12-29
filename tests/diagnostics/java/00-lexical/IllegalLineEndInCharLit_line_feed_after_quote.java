//! tests: J00009 line-feed-after-quote
//! at: J00009@4:20
//! verdict: javac 27.0.1.1 reject h=a5d37f5ae4ffd967 compiler.err.illegal.line.end.in.char.lit@4:20
class A { char c = '
'; }