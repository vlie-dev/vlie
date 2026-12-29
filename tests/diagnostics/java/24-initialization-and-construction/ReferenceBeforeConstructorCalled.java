//! verdict: javac 27.0.1.1 reject h=cd2e022eef13227c compiler.err.cant.ref.before.ctor.called@2:32
class A { int n; A() { int k = n; super(); } }
                            // ^ J24002 field-read-before-super
