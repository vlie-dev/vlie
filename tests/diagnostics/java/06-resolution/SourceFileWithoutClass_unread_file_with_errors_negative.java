//! tests: J06010 unread-source-path-file
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b8277716877dcbb1
// ===== file: sourcepath/r/Unused.java =====
package q;

class Unused {
    int x = "s";
    Missing m;
}
// ===== file: Main.java =====
class Main {
    String s;
}
