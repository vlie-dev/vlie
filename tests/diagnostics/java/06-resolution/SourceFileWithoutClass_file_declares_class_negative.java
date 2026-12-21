//! tests: J06010 source-path-file-declares-class
//! expect: none
//! verdict: javac 25.0.5 accept h=6782118deb9cfde5
// ===== file: sourcepath/p/A.java =====
package p;

public class A { }
// ===== file: Main.java =====
class Main {
    p.A a;
}
