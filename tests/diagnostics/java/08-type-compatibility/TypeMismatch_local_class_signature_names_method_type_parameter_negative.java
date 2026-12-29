//! tests: J08001 local-class-signature-names-method-type-parameter
//! expect: none
//! verdict: javac 27.0.1.1 accept h=59240ba5ca613359
// ===== file: p/T.java =====
package p;

public class T {}
// ===== file: p/Locals.java =====
package p;

import java.util.List;

// A local or anonymous class's member signature names the declaring method's
// type parameter `T`, which shadows the class `p.T` (JLS 6.4.1), read at a
// use of the member: a method's return type, a generic method's return
// type, a field's type and a parameter's type.
class Locals {
    <T> T method(T t) {
        class Holder {
            T get() { return t; }
        }
        return new Holder().get();
    }

    <T> T generic(T t) {
        class Maker {
            <U> T make(U ignored) { return t; }
        }
        return new Maker().make(1);
    }

    <T> T field(T t) {
        class Box {
            T value = t;
        }
        T v = new Box().value;
        return v;
    }

    <T> List<T> parameter(T t, List<T> out) {
        class Sink {
            void put(T x) { out.add(x); }
        }
        new Sink().put(t);
        return out;
    }

    <T> T anonymous(T t) {
        return new Object() {
            T get() { return t; }
        }.get();
    }
}
