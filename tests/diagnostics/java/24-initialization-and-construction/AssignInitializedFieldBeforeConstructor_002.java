//! verdict: javac 27.0.1.1 reject h=80b25357d2ddf03e compiler.err.cant.assign.initialized.before.ctor.called@2:39
class B { int a = 0; int b = 0; B() { a = 5; super(); } }
                                   // ^ J24003 simple-name-assignment-before-super
