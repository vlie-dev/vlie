//! source: 27
//! module-options: :lib --add-exports java.base/sun.nio.ch=ALL-UNNAMED
//! tests: J04012 unexported-jdk-class-named-by-class-path-signature
//! verdict: javac 27.0.1.1 reject h=350c004b20464c37 compiler.err.cant.access(compiler.misc.class.file.not.found,-)@25:30
// ===== file: lib/api/Api.java =====
// MODULE: :lib ->
// Build module :lib exports sun.nio.ch to its unnamed module, so its
// signature names DirectBuffer legally. :app's unnamed module reads that
// signature from the class path without the export, so javac never finds
// DirectBuffer and reports `cant.access` at the call, not an access error
// at the member.
package api;

public class Api {
    public static sun.nio.ch.DirectBuffer buffer() {
        return null;
    }
}
// ===== file: app/use/Use.java =====
// MODULE: :app -> :lib
package use;

class Use {
    long use() {
        return api.Api.buffer().address();
        //~^ J04012 unexported-jdk-class-named-by-class-path-signature
    }
}
