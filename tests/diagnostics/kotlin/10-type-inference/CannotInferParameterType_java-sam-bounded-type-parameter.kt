//! tests: K10006 java-sam-bounded-type-parameter
//! verdict: kotlinc 2.4.20 reject h=8c32fe8e49f7835a UNRESOLVED_REFERENCE@39:9 CANNOT_INFER_VALUE_PARAMETER_TYPE@39:16
// ===== file: repro/JavaEnv.java =====
package repro;

public class JavaEnv {
    public interface Txn {
        void run(Object tx);
    }

    public void exec(Txn t) {}
}
// ===== file: repro/OtherJavaEnv.java =====
package repro;

public interface OtherJavaEnv {
    void exec(int n);
}
// ===== file: repro/Use.kt =====
package repro

interface Marker

fun <T : JavaEnv> prepare(creator: () -> T) {
    val env = creator()
    env.exec { tx -> tx.hashCode() } //~ K46001
}

fun <T> prepareIntersection(env: T) where T : JavaEnv, T : Marker {
    env.exec { tx -> tx?.hashCode() }
}

fun <T> prepareCompetingBounds(env: T) where T : OtherJavaEnv, T : JavaEnv {
    env.exec { tx -> tx?.hashCode() }
    env.exec(1)
}

fun <T> unbounded(env: T) {
    env.exec { tx -> tx.hashCode() } //~ K06004
}
