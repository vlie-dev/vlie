//! tests: J09002 package-qualified-static-member
//! verdict: javac 27.0.1.1 reject h=5c498dd47417f497 compiler.err.cant.select.static.class.from.param.type@5:25
package p;
class Outer<T> { static class Member {} }
class Use { p.Outer<Use>.Member value; }
//~^ J09002 package-qualified-static-member
