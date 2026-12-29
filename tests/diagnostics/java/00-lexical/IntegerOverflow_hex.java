//! verdict: javac 27.0.1.1 reject h=d4df90a822f2a4f0 compiler.err.int.number.too.large@2:19
class A { int x = 0x1_0000_0000; }
//                ^^^^^^^^^^^^^ J00028 hex-literal-above-range
