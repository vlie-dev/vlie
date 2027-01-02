//! kotlin-module-name: retention_alias
//! xlint: classfile
//! tests: J33056 enum-class-of-a-kotlin-source-retention-alias-not-read
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d8aa45d8e3bf951a
// ===== file: e/p/E.java =====
// MODULE: :e ->
package p;
public enum E { X }
// ===== file: a/p/Ann.kt =====
// MODULE: :a -> :e
package p

import kotlin.annotation.Retention as Keep
import kotlin.annotation.AnnotationRetention.SOURCE as NoClassFile

@Keep(NoClassFile)
annotation class Ann(val e: E)
// ===== file: c/p/C.kt =====
// MODULE: :c -> :a, :e
package p

@Ann(E.X)
class C
// ===== file: use/U.java =====
// MODULE: :use -> :a, :c
// C's source-retained annotation is absent from its class file, so javac
// does not try to complete the enum omitted from this compilation.
class U {
    p.C c;
}
