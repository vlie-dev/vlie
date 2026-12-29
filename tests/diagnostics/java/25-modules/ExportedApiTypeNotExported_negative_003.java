//! tests: J25021 unnamed-module
//! expect: none
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=292cd5ddbd3a2f99
// ===== file: m/internal/I.java =====
package m.internal;

public class I {}
// ===== file: m/api/A.java =====
package m.api;

import m.internal.I;

public class A {
    public I get() { return null; }
}
