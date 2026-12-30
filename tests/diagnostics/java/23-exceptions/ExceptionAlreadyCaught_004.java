//! verdict: javac 27.0.1.1 reject h=8179850e93e2cfce compiler.err.except.already.caught@3:61
class E1 extends RuntimeException {} class E2 extends E1 {} class Other extends RuntimeException {}
class T { void f() { try { } catch (E1 e) {} catch (Other | E2 e) {} } }
//                                                          ^^ J23004 multi-catch-alternative-already-caught
