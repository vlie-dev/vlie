//! tests: J23002 superclass-ctor-throws-unchecked
//! tests: J23002 superclass-ctor-throws-nothing
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b93a8d8e67d130fc
class A1 { A1() throws java.lang.RuntimeException {} }
class B1 extends A1 {}
class A3 { A3() {} }
class B3 extends A3 {}
