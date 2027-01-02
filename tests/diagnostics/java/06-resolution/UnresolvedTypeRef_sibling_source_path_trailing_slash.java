//! tests: J06007 type-on-a-sibling-compilations-source-path
//! varies: explicit trailing slash on -sourcepath entries
//! module-options: :app -sourcepath sourcepath/app/
//! module-options: :other -sourcepath sourcepath/other/
//! verdict: javac 27.0.1.1 reject h=af28fa532eb9b6b5 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@50:6 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@54:21
// ===== file: sourcepath/app/p/Shared.java =====
package p;

public class Shared {
    public int app() {
        return 1;
    }
}
// ===== file: sourcepath/other/p/Shared.java =====
package p;

public class Shared {
    public int other() {
        return 1;
    }
}
// ===== file: sourcepath/other/p/Base.java =====
package p;

public class Base {
    public int base() {
        return 1;
    }
}
// ===== file: sourcepath/other/p/Only.java =====
package p;

public class Only extends Base { }
// ===== file: other/q/Other.java =====
// MODULE: :other ->
package q;

class Other {
    int use(p.Shared shared, p.Only only) {
        return shared.other() + only.base();
    }
}
// ===== file: app/q/App.java =====
// MODULE: :app ->
// javac normalizes trailing slashes on -sourcepath entries, so :app still
// reads its own `Shared` and rejects :other's `Only`.
package q;

class App {
    p.Only only; //~ J06007

    int use(p.Shared shared) {
        return shared.app()
            + shared.other(); //~ J06005
    }
}
