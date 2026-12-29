//! verdict: javac 27.0.1.1 reject h=cc060336fcfb5cfb compiler.err.no.switch.expression@2:50
class Foo { void f(int x) { switch (x) { case 1: yield 1; default: } } }
//                                               ^^^^^^^^ J19005 yield-in-switch-statement
