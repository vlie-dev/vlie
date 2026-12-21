//! verdict: javac 25.0.5 reject h=8074fba012325a36 compiler.err.cant.ref.before.ctor.called@2:39 compiler.err.cant.ref.before.ctor.called@2:43
class B { int f; int g; B() { int t = f + g; super(); } }
                                   // ^ J24002 field-read-before-super
                                       // ^ J24002 field-read-before-super
