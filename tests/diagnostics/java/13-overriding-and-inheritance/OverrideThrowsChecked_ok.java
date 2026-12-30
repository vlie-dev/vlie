//! tests: J13006 narrower-checked-exception
//! tests: J13006 unchecked-exception
//! expect: none
//! verdict: javac 27.0.1.1 accept h=56294701346b8921
class Sub2 extends java.lang.Exception {}
class Base { void m() throws java.lang.Exception {} }
class Sub extends Base { void m() throws Sub2 {} }
class Unchecked { void m() {} }
class UncheckedSub extends Unchecked { void m() throws java.lang.RuntimeException {} }
