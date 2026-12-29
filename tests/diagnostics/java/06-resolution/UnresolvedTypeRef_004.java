//! tests: J06007 qualified-inner-class-creation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e61ea61303237e21
// ===== file: lib/Outer.java =====
package lib; public class Outer { public class Inner { public Inner() {} public class Deep { public Deep() {} } } }
// ===== file: app/Use.java =====
package app; import lib.Outer; class Use { void run() { Outer outer = new Outer(); Outer.Inner inner = outer.new Inner(); Object deep = inner.new Deep(); } }
