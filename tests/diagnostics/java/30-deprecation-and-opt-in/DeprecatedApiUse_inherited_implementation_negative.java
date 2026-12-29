//! tests: J30002 inherited-implementation-exempt
//! expect: none
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=bb5396aeda3b9971
// The interface reached through a superclass, which javac's
// `isDeprecatedOverrideIgnorable` passes over, a class that declares the
// method itself as deprecated, and a deprecated class.
// ===== file: p/Hasher.java =====
package p;

public interface Hasher {
    @Deprecated
    int hashCode();
}
// ===== file: q/U.java =====
package q;

import p.Hasher;

abstract class Direct implements Hasher {
    @Deprecated
    public int hashCode() {
        return 1;
    }
}

abstract class Indirect extends Direct {}

@Deprecated
abstract class Retired implements Hasher {}
