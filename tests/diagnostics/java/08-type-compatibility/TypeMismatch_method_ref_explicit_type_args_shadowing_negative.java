//! tests: J08001 method-ref-explicit-type-args-shadowing
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b004f8089b394529
// JLS 6.4.1, 15.13.1: an explicit-type-argument method reference to a generic
// method whose type parameter shadows the receiver class's type parameter
// resolves the method's return type against the method's own type parameter,
// not the receiver's class type argument — across source, classpath, local,
// and anonymous owners.
// ===== file: classpath/lib/lib/LibEPR.java =====
package lib;

public abstract class LibEPR {}
// ===== file: classpath/lib/lib/SubLibEPR.java =====
package lib;

public final class SubLibEPR extends LibEPR {}
// ===== file: classpath/lib/lib/LibE1.java =====
package lib;

public class LibE1<T> {
    public <T extends LibEPR> T get(Class<T> clazz) {
        return null;
    }
}
// ===== file: Use.java =====
package p;

import lib.LibE1;
import lib.LibEPR;
import lib.SubLibEPR;

abstract class EPR {}

final class SubEPR extends EPR {}

class E1<T> {
    public <T extends EPR> T get(Class<T> clazz) {
        return null;
    }
}

interface Fn<A, R> {
    R apply(A a);
}

class Use {
    static void take(Fn<Class<SubEPR>, EPR> f) {}

    static void take(int unused) {}

    static void takeLib(Fn<Class<SubLibEPR>, LibEPR> f) {}

    static void takeLib(int unused) {}

    static <R> R call(Fn<Class<SubEPR>, R> f) {
        return f.apply(SubEPR.class);
    }

    static <R> R callLib(Fn<Class<SubLibEPR>, R> f) {
        return f.apply(SubLibEPR.class);
    }

    void check(E1<String> e1, LibE1<String> libE1) {
        class LocalE1<T> {
            public <T extends EPR> T get(Class<T> clazz) {
                return null;
            }
        }
        LocalE1<String> localE1 = new LocalE1<>();
        var anon = new E1<String>() {
            public <T extends EPR> T own(Class<T> clazz) {
                return null;
            }
        };

        take(e1::<SubEPR>get);
        takeLib(libE1::<SubLibEPR>get);
        take(localE1::<SubEPR>get);
        take(anon::<SubEPR>own);

        EPR r1 = call(e1::<SubEPR>get);
        LibEPR r2 = callLib(libE1::<SubLibEPR>get);
        EPR r3 = call(localE1::<SubEPR>get);
        EPR r4 = call(anon::<SubEPR>own);
    }
}
