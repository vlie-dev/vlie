//! verdict: javac 27.0.1.1 reject h=f6fdf8388ab75c99 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@16:9 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@17:9 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@18:9 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@19:9 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@20:9 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.method)@21:12 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.method)@22:12 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.method)@23:10 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.method)@24:20 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.method)@25:22
// ===== file: classpath/lib/lib/Binary.java =====
package lib;
public record Binary(int x) {}
// ===== file: Use.java =====
package demo;

record Point(int x, int y) {}
record Compact(int x) { Compact {} }
interface A {}
interface B {}
class Use {
    <T> void calls(int[] arr, T t, java.util.List<?> list, Object obj) throws InterruptedException {
        record Local(int x) {}
        class Plain {}
        new Point(1, 2, 3); //~ J11001 record-arity
        new Compact(); //~ J11001 record-arity
        new Local(); //~ J11001 record-arity
        new lib.Binary(); //~ J11001 record-arity
        new Plain(1); //~ J11001 local-default-arity
        arr.equals(1, 2); //~ J11001 object-arity
        arr.clone(1); //~ J11001 object-arity
        t.notify(1); //~ J11001 object-arity
        list.get(0).hashCode(1); //~ J11001 object-arity
        ((A & B) obj).toString(1); //~ J11001 object-arity
    }
}
