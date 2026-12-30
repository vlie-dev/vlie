//! tests: J06007 package-on-source-path
//! verdict: javac 27.0.1.1 reject h=60db9cef34a14fe1 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@9:6
// ===== file: sourcepath/p/A.java =====
package p;

public class A { }
// ===== file: Main.java =====
class Main {
    p.Nope n;
//~^ J06007 package-on-source-path
}
