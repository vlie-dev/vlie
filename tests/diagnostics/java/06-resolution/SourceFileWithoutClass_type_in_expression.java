//! tests: J06010 type-in-expression
//! verdict: javac 27.0.1.1 reject h=afeef37cf32cb304 compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@51:22 compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@53:22 compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@55:27 compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@57:33 compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@62:35 compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@64:35 compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@69:21 compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@71:25 compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@73:25 compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@75:31
// ===== file: sourcepath/p/A.java =====
package q;

class A { }
// ===== file: sourcepath/p/B.java =====
package q;

class B { }
// ===== file: sourcepath/p/C.java =====
package q;

class C { }
// ===== file: sourcepath/p/D.java =====
package q;

class D { }
// ===== file: sourcepath/p/E.java =====
package q;

class E { }
// ===== file: sourcepath/p/F.java =====
package q;

class F { }
// ===== file: sourcepath/p/G.java =====
package q;

class G { }
// ===== file: sourcepath/p/H.java =====
package q;

class H { }
// ===== file: sourcepath/p/I.java =====
package q;

class I { }
// ===== file: sourcepath/p/J.java =====
package q;

class J { }
// ===== file: Main.java =====
import java.util.List;
import java.util.function.Supplier;

// javac reports a qualified name at the `.` before its last name, in a type
// inside an expression as in a declaration.
class Main {
    void casts(Object o) {
        Object a = (p.A) o;
//                  ^ J06010
        Object b = (p.B[]) o;
//                  ^ J06010
        Object c = (List<p.C>) o;
//                         ^ J06010
        Object d = (Runnable & p.D) o;
//                             ^ J06010
    }

    void tests(Object o) {
        boolean e = o instanceof p.E;
//                               ^ J06010
        boolean f = o instanceof p.F f1;
//                               ^ J06010
    }

    void others() {
        Object g = p.G.class;
//                 ^ J06010
        Object h = new p.H<String>();
//                     ^ J06010
        Object i = new p.I[1];
//                     ^ J06010
        Supplier<Object> j = p.J::new;
//                           ^ J06010
    }
}
