//! tests: J25021 member-signature
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=fd824fa4dcb31e38 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@25:12 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@27:12 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@29:24 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@31:21 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@33:31 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@35:23 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@37:27 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@39:12 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@41:16 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@41:19 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@44:14
// ===== file: m/module-info.java =====
module m {
    exports m.api;
}
// ===== file: m/m/internal/I.java =====
package m.internal;

public class I {}
// ===== file: m/m/internal/Ex.java =====
package m.internal;

public class Ex extends Exception {}
// ===== file: m/m/api/A.java =====
package m.api;

import java.util.List;
import java.util.Map;
import m.internal.Ex;
import m.internal.I;

public class A {
    public I field;
    //~^ J25021 member-signature
    public I get() { return null; }
    //~^ J25021 member-signature
    protected void put(I value) {}
    //~^ J25021 member-signature
    public void all(I... values) {}
    //~^ J25021 member-signature
    public void fail() throws Ex {}
    //~^ J25021 member-signature
    public <T extends I> void bound(T value) {}
    //~^ J25021 member-signature
    public List<? extends I> wildcard() { return null; }
    //~^ J25021 member-signature
    public I[][] matrix() { return null; }
    //~^ J25021 member-signature
    public Map<I, I> twice() { return null; }
    //~^ J25021 member-signature
    //~^^ J25021 member-signature
    public A(I value) {}
    //~^ J25021 member-signature
}
