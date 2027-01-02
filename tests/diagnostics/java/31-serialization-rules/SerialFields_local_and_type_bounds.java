//! tests: J31002 local-nonconstant-uid
//! tests: J31009 local-field
//! tests: J31009 nonserializable-bound
//! xlint: serial
//! verdict: javac 27.0.1.1 accept h=0035e93444df4a09 compiler.warn.constant.SVUID@12:39 compiler.warn.non.serializable.instance.field@14:15 compiler.warn.non.serializable.instance.field@17:15 compiler.warn.non.serializable.instance.field@26:7
import java.io.Serializable;
class LocalFields<T extends Serializable> {
    static long next() { return 1; }
    <M extends Serializable, N> void f() {
        class T {}
        class Local implements Serializable {
            private static final long serialVersionUID = next();
//~^ J31002 local-nonconstant-uid
            T plain;
//~^ J31009 local-field
            M safe;
            N unknown;
//~^ J31009 nonserializable-bound
        }
    }
}
class Bounds<T extends Object & Serializable, U extends T, V extends Object> implements Serializable {
    private static final long serialVersionUID = 1;
    T intersection;
    U transitive;
    V plain;
//~^ J31009 nonserializable-bound
    U[] array;
}
