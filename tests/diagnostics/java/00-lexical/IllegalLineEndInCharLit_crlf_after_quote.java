//! tests: J00009 crlf-after-quote
//! at: J00009@4:20
//! verdict: javac 27.0.1.1 reject h=888e5bf6f1ecb65e compiler.err.illegal.line.end.in.char.lit@4:20
class A { char c = '
'; }