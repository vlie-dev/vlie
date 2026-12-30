//! tests: J23003 catch-of-thrown-type
//! tests: J23003 catch-of-supertype-of-thrown
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a60bf4c3cca40942
class Ex extends java.lang.Exception {}
class Base extends java.lang.Exception {}
class Sub extends Base {}
class A {
  void g() throws Sub {}
  void thrown() { try { g(); } catch (Sub e) {} }
  void supertypeCatch() throws Base { try { g(); } catch (Base b) {} }
}
