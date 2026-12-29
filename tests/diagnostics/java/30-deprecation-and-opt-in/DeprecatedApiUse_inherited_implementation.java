//! tests: J30002 inherited-implementation-of-deprecated-interface-method
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=b579ef47c8f7fdec compiler.warn.has.been.deprecated@24:10 compiler.warn.has.been.deprecated@28:29 compiler.warn.has.been.deprecated@40:21
// A class that names an interface directly and inherits `Object`'s
// `hashCode()` as the implementation of the interface's deprecated one, a
// named class and an anonymous one, as guava's `AbstractHasher` does, and
// a class of the interface's own outermost class, which the exemption
// doesn't reach, because javac compares the outermost classes of the two
// methods, `Object` and `Outer`.
// ===== file: p/Hasher.java =====
package p;

public interface Hasher {
    @Deprecated
    int hashCode();

    void put(int i);
}
// ===== file: q/U.java =====
package q;

import p.Hasher;

abstract class AbstractHasher implements Hasher {}
//~^ J30002 inherited-implementation-of-deprecated-interface-method

class Use {
    Hasher h = new Hasher() {
    //~^ J30002 inherited-implementation-of-deprecated-interface-method
        public void put(int i) {}
    };
}

class Outer {
    interface Own {
        @Deprecated
        int hashCode();
    }

    abstract static class Impl implements Own {}
    //~^ J30002 inherited-implementation-of-deprecated-interface-method
}
