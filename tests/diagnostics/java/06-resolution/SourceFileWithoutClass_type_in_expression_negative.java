//! tests: J06010 type-in-expression-declared
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f431c7bda6f04687
// ===== file: sourcepath/p/A.java =====
package p;

public class A { }
// ===== file: Main.java =====
import java.util.List;
import java.util.function.Supplier;

class Main {
    void types(Object o) {
        Object a = (p.A) o;
        Object b = (p.A[]) o;
        Object c = (p.A & Runnable) o;
        List<p.A> d = (List<p.A>) null;
        boolean e = o instanceof p.A;
        boolean f = o instanceof p.A f1;
        Object g = p.A.class;
        Object h = new p.A();
        Object i = new p.A[1];
        Supplier<Object> j = p.A::new;
    }
}
