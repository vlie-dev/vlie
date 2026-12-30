//! verdict: javac 27.0.1.1 reject h=ee3dc0a5c0015fe6 compiler.err.import.requires.canonical@10:17
// ===== file: Base.java =====
package p;
public class Base { public static class Inner {} }
// ===== file: Derived.java =====
package p;
public class Derived extends Base {}
// ===== file: Use.java =====
package p;
import p.Derived.Inner;
//~^ J03005 member-type-inherited-from-source-supertype
class Use { Inner i; }
