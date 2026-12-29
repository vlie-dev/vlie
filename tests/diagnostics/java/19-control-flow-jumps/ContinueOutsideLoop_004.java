//! verdict: javac 27.0.1.1 reject h=0e43b82fcf57299b compiler.err.cont.outside.loop@2:50
class Foo { void f(int x) { switch (x) { case 1: continue; default: } } }
//                                               ^^^^^^^^^ J19003 continue-in-switch-statement
