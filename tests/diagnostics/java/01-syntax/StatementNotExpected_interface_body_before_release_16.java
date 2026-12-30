//! tests: J01075 interface-body-before-release-16
//! release: 11
//! verdict: javac 27.0.1.1 reject h=852934c66af873a6 compiler.err.class.not.allowed@4:41
class T { void f(boolean b) { while (b) interface I {} } } //~ J01075 interface-body-before-release-16
