//! tests: J00009 line-feed-after-quote
//! at: J00009@4:29
//! verdict: javac 25.0.5 reject h=bd834333ec8162dc compiler.err.illegal.line.end.in.char.lit@4:29
class A { char m() { return '
'; } }