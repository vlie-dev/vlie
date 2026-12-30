//! tests: J04001 interface-field-past-hiding-path
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6cfa31e5cef29851
// `J` is reached first through `Mid`, whose private `X` hides `J.X` on
// that path, and later through `K` and `L`, where nothing hides it, so the
// class inherits `J.X`, as javac's `Resolve.findField` searches each
// interface path on its own.
// ===== file: p/J.java =====
package p;

public interface J {
    String X = "j";
}
// ===== file: p/Mid.java =====
package p;

public class Mid implements J {
    private static final Object X = new Object();
}
// ===== file: q/L.java =====
package q;

public interface L extends p.J {
}
// ===== file: q/K.java =====
package q;

public interface K extends L {
}
// ===== file: q/C.java =====
package q;

class C extends p.Mid implements K {
    int size() {
        return X.length();
    }
}
