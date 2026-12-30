//! tests: J10003 generic-method-of-a-raw-local-or-anonymous-subclass
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7bc5e16d989a8ef9
// A local or an anonymous class extending a raw type inherits its members
// erased (JLS 4.8), so an unqualified call to the generic `put` infers no
// type variable whose bound `"x"` could violate.
class Box<T extends CharSequence> {
    <U extends T> void put(U u) {}
}

@SuppressWarnings({"rawtypes", "unchecked"})
class Use {
    void f() {
        class Local extends Box {
            void g() {
                put("x");
            }
        }
        new Box() {
            void g() {
                put("x");
            }
        };
    }
}
