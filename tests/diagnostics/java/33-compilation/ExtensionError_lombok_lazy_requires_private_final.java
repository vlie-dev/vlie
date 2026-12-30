//! processors: lombok
//! verdict: javac 27.0.1.1 reject h=1b4e867cdabce1d7 compiler.err.proc.messager@16:5 compiler.err.proc.messager@18:5
// ===== file: lombok/Generated.java =====
package lombok;
public @interface Generated {}
// ===== file: lombok/Getter.java =====
package lombok;
public @interface Getter { boolean lazy() default false; }
// ===== file: p/LZ.java =====
package p;

import lombok.Getter;

// Lombok refuses a lazy getter on a field that isn't private and final.
class LZ {
    @Getter(lazy = true) final int notPrivate = 1;
//~^ J33059 lombok-lazy-requires-private-final
    @Getter(lazy = true) private int notFinal = 2;
//~^ J33059 lombok-lazy-requires-private-final
}
