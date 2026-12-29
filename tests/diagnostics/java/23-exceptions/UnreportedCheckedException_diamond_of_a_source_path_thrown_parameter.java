//! tests: J23001 diamond-of-a-source-path-thrown-parameter
//! module-options: :app -sourcepath sourcepath/app
//! verdict: javac 27.0.1.1 reject h=7562f3e332dee352 compiler.err.unreported.exception.need.to.catch.or.throw@25:19
// ===== file: sourcepath/app/p/Op.java =====
package p;

public interface Op<T, X extends Exception> {
    T call() throws X;
}
// ===== file: app/q/Names.java =====
// MODULE: :app ->
// javac reads `Op` from the source path as it reads a class it compiles, so
// the diamond's `X` is its bound, `Exception`, where a class file's would be
// `RuntimeException`.
package q;

import p.Op;

class Names {
    static <R, X extends Exception> R run(Op<? extends R, X> op) throws X {
        return op.call();
    }

    static String anonymous() {
        return run(new Op<>() { //~ J23001
            @Override
            public String call() {
                return "a";
            }
        });
    }

    static String explicit() {
        return run(new Op<String, RuntimeException>() {
            @Override
            public String call() {
                return "a";
            }
        });
    }
}
