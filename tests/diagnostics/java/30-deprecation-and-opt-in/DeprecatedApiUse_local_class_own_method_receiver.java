//! tests: J30002 local-class-own-method-receiver
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=c1f5a3782aa22df4 compiler.warn.has.been.deprecated@38:33 compiler.warn.has.been.deprecated@49:27
// ===== file: lib/Registry.java =====
package lib;

public class Registry<T> extends java.util.AbstractList<T> {
    @Deprecated
    public boolean add(T t) { return true; }

    public T get(int index) { return null; }

    public int size() { return 0; }

    public static <U> Registry<U> lookup(Class<U> type) { return null; }
}
// ===== file: Views.java =====
// A deprecated method called on what a local or an anonymous class's own
// method returns, the method named by its simple name, is a use javac's
// `Attr.visitApply` checks like any other; the receiver's type is the
// method's declared return type.
import java.util.AbstractList;
import java.util.List;
import lib.Registry;

class Views {
    static <T> List<T> view(final Class<T> type) {
        return new AbstractList<T>() {
            private Registry<T> storage() {
                return Registry.lookup(type);
            }

            public T get(int index) { return storage().get(index); }

            public int size() { return storage().size(); }

            public boolean add(T t) {
                return storage().add(t);
//                              ^ J30002 local-class-own-method-receiver
            }
        };
    }

    void local() {
        class Holder {
            Registry<String> registry() { return null; }

            void fill() {
                registry().add("a");
//                        ^ J30002 local-class-own-method-receiver
                String first = registry().get(0);
            }
        }
    }
}
