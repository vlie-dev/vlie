//! tests: J09021 generic-local-class-this
//! expect: none
//! xlint: unchecked,rawtypes
//! verdict: javac 27.0.1.1 accept h=66cd4f9c3d63b9c1
// `this` in a generic local class has the class applied to its own type
// parameters, never the raw class (JLS 8.1.2), so assigning its fields and
// calling its methods through `this` is no unchecked access.
import java.util.List;

class Locals {
    void m() {
        class Holder<D> {
            private final D data;

            private List<D> items;

            Holder(D data) {
                this.data = data;
            }

            void fill(List<D> items) {
                this.items = items;
                this.add(items);
            }

            void add(List<D> more) { }
        }

        abstract class Builder<This extends Builder<This>> {
            protected This instance;

            private String foo;

            public This setFoo(String foo) {
                this.foo = foo;
                return this.instance;
            }
        }
    }
}
