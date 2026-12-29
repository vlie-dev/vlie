//! tests: J11006 explicit-type-arg-bound-eliminates-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1a7706cddee3df7d
class ExplicitBoundOverload {
    interface Item {}
    static class Project implements Item {}
    <T extends Item> T copy(T item, String name) { return item; }
    <T extends Project> T copy(T item, String name, Object... ignored) { return item; }
    Item run(Item item) {
        return this.<Item>copy(item, "x");
    }
}
