//! tests: J25021 nested-type-arguments
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=cafa380495d1be6e compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@23:16 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@23:25 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@23:38
// ===== file: m/module-info.java =====
module m {
    exports m.api;
}
// ===== file: m/m/internal/I.java =====
package m.internal;
public class I {}
// ===== file: m/m/internal/Box.java =====
package m.internal;
public class Box<T> {}
// ===== file: m/m/api/A.java =====
package m.api;

import java.util.List;
import java.util.Map;
import m.internal.Box;
import m.internal.I;

public class A {
    public Map<Box<List<I>>, ? super I[]> get() { return null; }
    //~^ J25021 nested-type-arguments
    //~^^ J25021 nested-type-arguments
    //~^^^ J25021 nested-type-arguments
}
