//! release: 17
//! expect: none
//! verdict: javac 27.0.1.1 accept h=dcc2c7f62f6cad4d
// ===== file: c/Base.java =====
package c;

public class Base {
    protected void hook() {}
}
// ===== file: b/B.java =====
package b;

import static a.A.*;

import c.*;

public class B extends Base {
    public static final int WIDTH = 1;

    @Override
    protected void hook() {}
}
// ===== file: a/A.java =====
package a;

import static b.B.*;

import c.*;

// `Base` is looked up among the members of `B` too, whose own superclass is
// looked up among the members of `A`.
public class A extends Base {
    public static final int HEIGHT = 2;

    @Override
    protected void hook() {}

    Base widen(b.B other) {
        super.hook();
        return HEIGHT > WIDTH ? this : other;
    }
}
