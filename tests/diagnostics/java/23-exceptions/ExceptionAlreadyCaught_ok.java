//! tests: J23004 subclass-before-superclass
//! tests: J23004 unrelated-types
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ce08e9b95b8cc2b0
class E1 extends RuntimeException {} class E2 extends E1 {} class Other extends RuntimeException {}
class T {
  void work() {}
  void ordered() { try { work(); } catch (E2 e) {} catch (E1 e) {} }
  void unrelated() { try { work(); } catch (E1 e) {} catch (Other o) {} }
}
