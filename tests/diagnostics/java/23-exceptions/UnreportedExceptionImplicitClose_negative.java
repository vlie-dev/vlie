//! tests: J23005 close-exception-caught
//! tests: J23005 close-exception-declared
//! expect: none
//! verdict: javac 27.0.1.1 accept h=eef3587d8594122c
class Ex extends java.lang.Exception {}
class Res implements java.lang.AutoCloseable { public void close() throws Ex {} }
class A {
  void caught() { try (Res r = new Res()) {} catch (Ex e) {} }
  void declared() throws Ex { try (Res r = new Res()) {} }
}
