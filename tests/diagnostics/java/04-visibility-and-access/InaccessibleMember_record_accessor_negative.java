//! tests: J04001 record-accessor-is-public
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c066a4def33c74fc
// ===== file: Def.java =====
package a;

import java.util.List;

public interface Def<T> {
    List<Method<T>> methods();

    record Method<K>(List<K> executable, String[] names) {}
}
// ===== file: Use.java =====
package b;

import a.Def;
import java.util.List;

class Use<T> {
    int count(Def<T> def) {
        int n = 0;
        for (Def.Method<T> m : def.methods()) {
            n += m.executable().size() + m.names().length;
        }
        return n;
    }

    Def.Method<T> make(List<T> executable) {
        return new Def.Method<>(executable, new String[0]);
    }
}
