//! tests: J23003 constructor-throws-caught-type
//! expect: none
//! verdict: javac 25.0.5 accept h=e5143c88551f9c3a
class Ex extends java.lang.Exception {}
class R { R() throws Ex {} }
class A { void f() { try { new R(); } catch (Ex e) {} } }
