//! tests: J25021 documented-annotation
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=d5bd163c585db40e compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@31:2 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@34:6 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@36:22 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@38:13
// ===== file: m/module-info.java =====
module m {
    exports m.api;
}
// ===== file: m/m/internal/DocAnn.java =====
package m.internal;

import java.lang.annotation.Documented;

@Documented
public @interface DocAnn {}
// ===== file: m/m/internal/DocUse.java =====
package m.internal;

import java.lang.annotation.Documented;
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Documented
@Target(ElementType.TYPE_USE)
public @interface DocUse {}
// ===== file: m/m/api/D.java =====
package m.api;

import m.internal.DocAnn;
import m.internal.DocUse;

@DocAnn
//~^ J25021 documented-annotation
public class D {
    @DocAnn
    //~^ J25021 documented-annotation
    public void run(@DocAnn int count) {}
    //~^ J25021 documented-annotation
    public @DocUse String name() { return null; }
    //~^ J25021 documented-annotation
}
