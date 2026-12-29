//! tests: J04007 used-in-its-own-file-or-own-file-named
//! expect: none
//! xlint: auxiliaryclass
//! verdict: javac 27.0.1.1 accept h=bed9445cdde1cf4c
// ===== file: p/Y.java =====
package p;
public class Y {}
// ===== file: p/U.java =====
package p;
class U {
    Y y;
    Local l = new Local();
    int k = Local.v;
}
class Local {
    static int v;
    U back;
}
