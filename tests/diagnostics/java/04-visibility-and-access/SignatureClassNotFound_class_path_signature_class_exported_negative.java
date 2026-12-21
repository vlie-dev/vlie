//! source: 25
//! module-options: :lib --add-exports java.base/sun.nio.ch=ALL-UNNAMED
//! module-options: :app --add-exports java.base/sun.nio.ch=ALL-UNNAMED
//! tests: J04012 class-path-signature-class-visible
//! expect: none
//! verdict: javac 25.0.5 accept h=fd84c54a4446e1fe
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
