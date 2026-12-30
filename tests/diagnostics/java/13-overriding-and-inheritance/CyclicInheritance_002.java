//! verdict: javac 27.0.1.1 reject h=9b0a4d269e169cb2 compiler.err.cyclic.inheritance@2:1
class A extends B {} class B extends A {}
//~^ J13001
