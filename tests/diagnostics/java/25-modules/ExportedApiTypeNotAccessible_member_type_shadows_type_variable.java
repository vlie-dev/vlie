//! tests: J25020 member-type-shadows-type-variable
//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=3fed2e80e6f617ee compiler.warn.leaks.not.accessible(-,kindname.class)@14:12
// ===== file: m/module-info.java =====
module m {
    exports m.api;
}
// ===== file: m/m/api/Own.java =====
package m.api;

public class Own<T> {
    static class T {}

    public T shadowed() { return null; }
    //~^ J25020 member-type-shadows-type-variable
    public <T> T own() { return null; }
}
