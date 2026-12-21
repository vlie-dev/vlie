//! verdict: javac 25.0.5 reject h=65710fd67a1d5b8d compiler.err.call.to.super.not.allowed.in.enum.ctor@2:19
enum E { A; E() { super(); } }
               // ^^^^^^^ J24005 explicit-super-call
