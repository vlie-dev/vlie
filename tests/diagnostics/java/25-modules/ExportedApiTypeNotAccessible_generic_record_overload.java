//! tests: J25020 documented-annotation-not-public
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=7ee2cda5d10402a4 compiler.warn.leaks.not.accessible(-,kindname.class)@21:55
// ===== file: m/module-info.java =====
module m {
    exports m.api;
}
// ===== file: m/m/api/Doc.java =====
package m.api;

import java.lang.annotation.Documented;
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Documented
@Target(ElementType.PARAMETER)
@interface Doc {}
// ===== file: m/m/api/Generic.java =====
package m.api;

public record Generic<T extends Number, U extends T>(@Doc T value) {
    //~^ J25020 documented-annotation-not-public
    public <T extends CharSequence> Generic(T value) {
        this((U) null);
    }
}
