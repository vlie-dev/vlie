//! tests: J07004 member-of-the-outer-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e665a1ff4b3dad7b
// In `outer.new C()` the name `C` is a member type of the outer instance's
// type (JLS 15.9.1): `new Box().new Item()` creates the inner `Box.Item`, not
// the static `Item` the enclosing class declares.
class Shelf {
    interface Item {}

    static class Label {}

    class Box {
        class Item {}

        class Label {}
    }

    Object fill() {
        Object item = new Box().new Item();
        return new Box().new Label() {};
    }
}

class Local {
    static Object create() {
        class Outer {
            class Inner {}
        }
        return new Outer().new Inner();
    }
}
