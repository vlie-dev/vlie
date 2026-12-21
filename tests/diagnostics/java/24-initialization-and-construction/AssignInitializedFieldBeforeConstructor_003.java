//! verdict: javac 25.0.5 reject h=259cebf81c8ce991 compiler.err.cant.assign.initialized.before.ctor.called@2:37
class C { int m = 3; C(int x) { this.m = x; this(); } C() {} }
                                 // ^^ J24003 assignment-before-this-call
