//! source: 27
//! module-options: :lib --add-exports java.base/sun.nio.ch=ALL-UNNAMED
//! module-options: :app --add-exports java.base/sun.nio.ch=ALL-UNNAMED
//! tests: J04012 class-path-signature-class-visible
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6640f5d7f46da25e
// ===== file: lib/api/Api.java =====
// MODULE: :lib ->
// Both build modules export sun.nio.ch to their unnamed module, so :app
// finds the DirectBuffer that :lib's class-path signature names.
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
    }
}
