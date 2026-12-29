//! tests: J23003 constructor-throws-caught-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e5143c88551f9c3a
class Ex extends java.lang.Exception {}
class R { R() throws Ex {} }
class A { void f() { try { new R(); } catch (Ex e) {} } }
