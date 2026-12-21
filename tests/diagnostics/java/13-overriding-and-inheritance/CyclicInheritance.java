//! verdict: javac 25.0.5 reject h=721b58df9897803b compiler.err.cyclic.inheritance@2:1
class A extends A {}
//~^ J13001 self-extends
