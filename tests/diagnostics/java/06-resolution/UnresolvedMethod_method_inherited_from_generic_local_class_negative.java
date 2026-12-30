//! tests: J06005 method-inherited-from-generic-local-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ccfabcee103a0525
// A method a local class inherits from a generic local class is typed with
// the type arguments its `extends` clause gives (JLS 8.4.8, 4.5.2), as one
// inherited from a top-level class is: `get()` of `B<T>` through
// `C extends B<String>` is a `String`, and a self-typed builder's `This` is
// the subclass (spring-framework's `ExtendedBeanInfoTests`).
class LocalInherited {
    void typed() {
        abstract class B<T> {
            T get() {
                return null;
            }

            T pick(T first, T second) {
                return first;
            }
        }
        class C extends B<String> {}
        int n = new C().get().length();
        String s = new C().pick("a", "b");
        n += s.length();
    }

    void selfTyped() {
        abstract class Builder<This extends Builder<This>> {
            @SuppressWarnings("unchecked")
            protected final This instance = (This) this;

            This setFoo(String foo) {
                return instance;
            }
        }
        class Concrete extends Builder<Concrete> {
            Concrete setBar(int bar) {
                return this;
            }
        }
        Concrete c = new Concrete().setFoo("blue").setBar(42);
    }
}
