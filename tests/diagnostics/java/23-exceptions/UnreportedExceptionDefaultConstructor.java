//! verdict: javac 27.0.1.1 reject h=c873d086913a46e2 compiler.err.unreported.exception.default.constructor@3:1
class A { A() throws java.lang.Exception {} }
class B extends A {}
//~^ J23002 superclass-ctor-throws-checked
