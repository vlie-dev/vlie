//! verdict: javac 25.0.5 reject h=759da8637fa5a16e compiler.err.abstract.cant.be.accessed.directly(-,kindname.method)@18:62
class Use {
    void use() {
        class Base<T> {
            T held;
            T get() { return held; }
        }
        class Derived extends Base<String> {
            @Override String get() { return super.get().trim() + super.held.length(); }
            class Inner {
                String outer() { return Derived.super.get().trim(); }
            }
        }
        Base<String> anonymous = new Base<String>() {
            @Override String get() { return super.get().trim(); }
        };
        record Point(int x) {
            @Override public String toString() { return super.toString(); }
//                                                      ^ J07005
        }
    }
}
