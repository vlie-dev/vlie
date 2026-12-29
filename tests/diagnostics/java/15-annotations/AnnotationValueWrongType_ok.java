//! tests: J15004 matching-literal-kinds
//! tests: J15004 integral-widened-to-floating
//! expect: none
//! verdict: javac 27.0.1.1 accept h=80da8e791804319b
@interface Tag { int n(); String s(); boolean b(); }
@Tag(n = 3, s = "ok", b = true) class C {}
@interface Wide { double d(); }
@Wide(d = 5) class D {}
