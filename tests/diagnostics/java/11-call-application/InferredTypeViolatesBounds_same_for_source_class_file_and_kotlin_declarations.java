//! tests: J10003 same-for-every-declaration-origin
//! verdict: javac 27.0.1.1 reject h=bf21b327b1263b75 compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.method)@20:23 compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.method)@21:24
// ===== file: classpath/lib/c/Cp.java =====
package c;

import java.util.List;

public class Cp {
    public static <T extends Object & Comparable<? super T>> T max(List<? extends T> l) { return null; }
}
// ===== file: Use.java =====
import java.util.List;

class Src {
    static <T extends Object & Comparable<? super T>> T max(List<? extends T> l) { return null; }
}

class Use {
    void bound() {
        Object a = Src.max(List.of(new Object())); //~ J10003 same-for-every-declaration-origin
        Object b = c.Cp.max(List.of(new Object())); //~ J10003 same-for-every-declaration-origin
    }
}
