//! source: 27
//! module-options: :lib --add-exports java.base/sun.nio.ch=ALL-UNNAMED
//! tests: J04012 class-path-signature-class-read-through-a-local
//! verdict: javac 27.0.1.1 reject h=12f5388a81d3ac86 compiler.err.cant.access(compiler.misc.class.file.not.found,-)@24:31
// ===== file: lib/api/Api.java =====
// MODULE: :lib ->
// Build module :lib exports sun.nio.ch to its unnamed module, so its
// signature names DirectBuffer legally.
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
        // The local takes the erroneous type javac gives the call, so its
        // member reports nothing more.
        var b = api.Api.buffer();
        //~^ J04012 class-path-signature-class-read-through-a-local
        return b.address();
    }
}
