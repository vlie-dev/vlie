//! tests: J11004 same-for-every-declaration-origin
//! verdict: javac 27.0.1.1 reject h=4a25bd38b928ce9d compiler.err.cant.apply.symbol(compiler.misc.varargs.argument.mismatch,kindname.method)@18:12 compiler.err.cant.apply.symbol(compiler.misc.varargs.argument.mismatch,kindname.method)@19:13
// ===== file: classpath/lib/c/Cp.java =====
package c;

public class Cp {
    public static void vs(int... xs) {}

    public static <T> T first(T[] items) { return items[0]; }
}
// ===== file: Use.java =====
class Src {
    static void vs(int... xs) {}
}

class Use {
    void varargs() {
        Src.vs("a", "b"); //~ J11004 same-for-every-declaration-origin
        c.Cp.vs("a", "b"); //~ J11004 same-for-every-declaration-origin
        Src.vs(1, 2);
        c.Cp.vs(1, 2);
        String one = c.Cp.first(new String[] {"a"});
    }
}
