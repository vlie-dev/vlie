//! tests: J13012 overrides-superclass-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=56a7338c3f7951ee
class A { void f() {} } class B extends A { @Override void f() {} }
