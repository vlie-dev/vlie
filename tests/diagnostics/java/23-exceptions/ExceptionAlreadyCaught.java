//! verdict: javac 27.0.1.1 reject h=631ff9970c74864b compiler.err.except.already.caught@3:69
class E1 extends RuntimeException {} class E2 extends E1 {}
class T { void work() {} void f() { try { work(); } catch (E1 e) {} catch (E2 e) {} } }
//~^ J23004 subclass-after-superclass
