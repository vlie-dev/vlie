//! source: 27
//! module-options: :lib --add-exports java.base/sun.nio.ch=ALL-UNNAMED
//! tests: J04012 class-path-signature-class-reported-once-per-class
//! verdict: javac 27.0.1.1 reject h=e4967a36f07e91e5 compiler.err.cant.access(compiler.misc.class.file.not.found,-)@26:36
// ===== file: lib/api/Api.java =====
// MODULE: :lib ->
package api;

public class Api {
    public static sun.nio.ch.DirectBuffer buffer() {
        return null;
    }

    public static sun.nio.ch.DirectBuffer other() {
        return null;
    }
}
// ===== file: app/use/Use.java =====
// MODULE: :app -> :lib
package use;

class Use {
    long use() {
        // javac fails to find DirectBuffer once, at the first signature that
        // needs it, and every later one reads the same missing class.
        long first = api.Api.buffer().address();
        //~^ J04012 class-path-signature-class-reported-once-per-class
        return first + api.Api.other().address();
    }
}
