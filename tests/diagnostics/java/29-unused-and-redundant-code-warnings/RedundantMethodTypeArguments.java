//! tests: J29006 arguments-infer-alike
//! xlint: -XDfind=method
//! verdict: javac 27.0.1.1 accept h=7225e9ba4897ae33 compiler.warn.method.redundant.typeargs@10:37
class Calls {
    <Z> Z same(Z z) {
        return z;
    }

    void run() {
        Object s = this.<String>same("");
//~^ J29006 arguments-infer-alike
    }
}
