//! verdict: javac 27.0.1.1 reject h=7d2173252f9ffadc compiler.err.cant.ref.before.ctor.called@2:37
class C { int v; C(int x) { int w = v; this(); } C() {} }
                                 // ^ J24002 field-read-before-this-call
