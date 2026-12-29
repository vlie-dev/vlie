//! verdict: javac 27.0.1.1 reject h=69f7e5b1b6dea86e compiler.err.cant.assign.initialized.before.ctor.called@2:32
class A { int n = 1; A() { this.n = 2; super(); } }
                            // ^^ J24003 qualified-assignment-before-super
