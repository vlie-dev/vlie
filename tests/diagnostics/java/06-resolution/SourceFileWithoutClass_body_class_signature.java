//! tests: J06010 body-class-signature
//! verdict: javac 27.0.1.1 reject h=761ef9227e5f10cf compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@13:23
// ===== file: sourcepath/p/A.java =====
package p;

class B { }
// ===== file: Main.java =====
import p.*;

class Main {
    void m() {
        class Local {
            void take(A a) {}
//                    ^ J06010 body-class-signature
        }
    }
}
