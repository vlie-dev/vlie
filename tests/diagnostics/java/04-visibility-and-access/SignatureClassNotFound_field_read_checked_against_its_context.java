//! source: 27
//! module-options: :lib --add-exports java.base/sun.nio.ch=ALL-UNNAMED
//! tests: J04012 class-path-field-signature-class-checked-against-its-context
//! verdict: javac 27.0.1.1 reject h=5bfde6aaf45cc7d9 compiler.err.cant.access(compiler.misc.class.file.not.found,-)@21:32
// ===== file: lib/api/Api.java =====
// MODULE: :lib ->
package api;

public class Api {
    public static sun.nio.ch.DirectBuffer BUFFER;
}
// ===== file: app/use/Use.java =====
// MODULE: :app -> :lib
package use;

class Use {
    Object use() {
        // No member of the field's value is selected, so javac needs the
        // class where it checks the read against the variable's type, at the
        // field read's own `.`.
        Object buffer = api.Api.BUFFER;
        //~^ J04012 class-path-field-signature-class-checked-against-its-context
        return buffer;
    }
}
