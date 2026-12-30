//! tests: J25021 annotation-element
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=42282ffad1536c99 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@18:21 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@18:40
// ===== file: m/module-info.java =====
module m {
    exports m.api;
}
// ===== file: m/m/internal/I.java =====
package m.internal;

public class I {}
// ===== file: m/m/api/Ann.java =====
package m.api;

import m.internal.I;

public @interface Ann {
    Class<? extends I> value() default I.class;
    //~^ J25021 annotation-element
    //~^^ J25021 annotation-element
}
