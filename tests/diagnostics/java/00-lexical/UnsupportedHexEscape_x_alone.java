//! verdict: javac 27.0.1.1 reject h=d99138880212beeb compiler.err.illegal.esc.char@2:24
class A { String s = "\x"; }
                  // ^^^^ J00024 x-alone
