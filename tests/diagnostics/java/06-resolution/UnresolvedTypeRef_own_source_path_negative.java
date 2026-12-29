//! tests: J06007 type-on-own-source-path
//! expect: none
//! module-options: :app -sourcepath sourcepath/app
//! module-options: :other -sourcepath sourcepath/other
//! verdict: javac 27.0.1.1 accept h=7644af9b53b132bd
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
// ===== file: app/q/App.java =====
// MODULE: :app ->
package q;

class App {
    int use(p.Shared shared) {
        return shared.app();
    }
}
// ===== file: other/q/Other.java =====
// MODULE: :other ->
// `Only` and the class it extends come from this compilation's own source
// path, and so does its `Shared`.
package q;

class Other {
    int use(p.Shared shared, p.Only only) {
        return shared.other() + only.base();
    }
}
