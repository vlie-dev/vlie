//! tests: J06010 on-demand-import-in-body
//! verdict: javac 27.0.1.1 reject h=ddb4b9d90a32af36 compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@12:24
// ===== file: sourcepath/p/A.java =====
package p;

class B { }
// ===== file: Main.java =====
import p.*;

class Main {
    void m() {
        Object o = new A();
//~^ J06010 on-demand-import-in-body
    }
}
