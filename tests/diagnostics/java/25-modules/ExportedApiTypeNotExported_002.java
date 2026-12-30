//! tests: J25021 class-header
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=5d212c04983b913f compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@27:26 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@27:37 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@27:41 compiler.warn.leaks.not.accessible.unexported(-,kindname.interface)@27:55
// ===== file: m/module-info.java =====
module m {
    exports m.api;
}
// ===== file: m/m/internal/I.java =====
package m.internal;

public class I {}
// ===== file: m/m/internal/Iface.java =====
package m.internal;

public interface Iface {}
// ===== file: m/m/internal/Box.java =====
package m.internal;

public class Box<T> {}
// ===== file: m/m/api/B.java =====
package m.api;

import m.internal.Box;
import m.internal.I;
import m.internal.Iface;

public class B<T extends I> extends Box<I> implements Iface {
    //~^ J25021 class-header
    //~^^ J25021 class-header
    //~^^^ J25021 class-header
    //~^^^^ J25021 class-header
}
