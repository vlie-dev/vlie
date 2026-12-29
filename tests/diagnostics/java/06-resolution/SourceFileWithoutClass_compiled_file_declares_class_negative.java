//! tests: J06010 compiled-file-declares-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a4dad67738b033a3
// ===== file: sourcepath/p/A.java =====
package q;

class A { }
// ===== file: p/A.java =====
package p;

public class A { }
// ===== file: Main.java =====
class Main {
    p.A a;
}
