//! verdict: javac 27.0.1.1 reject h=3c63e923c76196a1 compiler.err.cant.apply.symbol(compiler.misc.varargs.argument.mismatch,kindname.constructor)@10:9 compiler.err.cant.apply.symbol(compiler.misc.varargs.argument.mismatch,kindname.constructor)@11:9 compiler.err.cant.apply.symbol(compiler.misc.varargs.argument.mismatch,kindname.constructor)@12:9
// ===== file: classpath/lib/lib/Many.java =====
package lib;
public record Many(int... xs) {}
// ===== file: Use.java =====
record Values(int... xs) { Values {} }
class Use {
    void calls() {
        record Local(int... xs) {}
        new Values(1, "bad"); //~ J11004 record-varargs
        new Local(1, "bad"); //~ J11004 record-varargs
        new lib.Many(1, "bad"); //~ J11004 record-varargs
        new lib.Many(1, 2);
    }
}
