//! verdict: javac 25.0.5 reject h=60a9b8cd17a0cc0c compiler.err.ret.outside.meth@2:25
class Baz { { if (true) return; } }
                     // ^^^^^^^ J19006 return-in-instance-initializer
