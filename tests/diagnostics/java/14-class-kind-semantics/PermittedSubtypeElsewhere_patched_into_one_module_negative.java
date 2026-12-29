//! tests: J14027 permitted-subtype-in-another-package-of-a-named-module
//! expect: none
//! verdict: javac 25.0.5 accept h=00b0ba304baaab0f
// ===== file: patchmodule/java.base/p/Base.java =====
package p;

public sealed interface Base permits q.Sub {}
// ===== file: patchmodule/java.base/q/Sub.java =====
package q;

public final class Sub implements p.Base {}
