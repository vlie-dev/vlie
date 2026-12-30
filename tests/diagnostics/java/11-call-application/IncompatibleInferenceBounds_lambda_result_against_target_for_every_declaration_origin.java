//! tests: J10002 lambda-result-against-target-for-every-declaration-origin
//! verdict: javac 27.0.1.1 reject h=8f96ccb985d2cbab compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@22:39 compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@23:40
// ===== file: classpath/lib/c/Cp.java =====
package c;

import java.util.concurrent.Callable;
import java.util.concurrent.Future;

public class Cp {
    public static <T> Future<T> submit(Callable<T> task) { return null; }
}
// ===== file: Use.java =====
import java.util.concurrent.Callable;
import java.util.concurrent.Future;

class Src {
    static <T> Future<T> submit(Callable<T> task) { return null; }
}

class Use {
    void target() {
        Future<Integer> a = Src.submit(() -> "x"); //~ J10002 lambda-result-against-target-for-every-declaration-origin
        Future<Integer> b = c.Cp.submit(() -> "x"); //~ J10002 lambda-result-against-target-for-every-declaration-origin
        Future<String> e = c.Cp.submit(() -> "x");
    }
}
