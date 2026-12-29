//! verdict: javac 27.0.1.1 reject h=a452647f9a213b04 compiler.err.override.incompatible.ret(compiler.misc.cant.override,-)@3:26
class A { int f() { return 0; } }
class B extends A { long f() { return 0; } }
//                       ^ J13004 primitive-return-widened
