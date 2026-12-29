//! source: 27
//! module-options: :lib --add-exports java.base/sun.nio.ch=ALL-UNNAMED
//! tests: J04012 class-path-field-signature-class-not-visible
//! verdict: javac 27.0.1.1 reject h=dabc678d3a699760 compiler.err.cant.access(compiler.misc.class.file.not.found,-)@20:30
// ===== file: lib/api/Api.java =====
// MODULE: :lib ->
// Build module :lib exports sun.nio.ch to its unnamed module, so its field's
// type names DirectBuffer legally.
package api;

public class Api {
    public static sun.nio.ch.DirectBuffer BUFFER;
}
// ===== file: app/use/Use.java =====
// MODULE: :app -> :lib
package use;

class Use {
    long use() {
        return api.Api.BUFFER.address();
        //~^ J04012 class-path-field-signature-class-not-visible
    }
}
