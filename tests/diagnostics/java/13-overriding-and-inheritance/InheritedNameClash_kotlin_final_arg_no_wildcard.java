//! kotlin-module-name: example
//! tests: J13023 kotlin-final-type-arg-no-wildcard
//! verdict: javac 27.0.1.1 reject h=6ab2388a51f8f521 compiler.err.name.clash.same.erasure.no.override@16:17
// ===== file: example/FinalArgApi.kt =====
package example

interface FinalArgApi {
    fun take(names: Set<String>)
}
// ===== file: example/JavaFinalArgApi.java =====
package example;

import java.util.Set;

public abstract class JavaFinalArgApi implements FinalArgApi {
    public void take(Set<? extends String> names) {}
    //          ^^^^ J13023
}
