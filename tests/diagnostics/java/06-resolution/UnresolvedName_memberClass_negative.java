//! tests: J06004 member-class-reaches-enclosing-members
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0dd3e107e57ed102
class Base {
    protected int inherited;
    void inheritedMethod() {}
}

class M extends Base {
    int outerField;
    void outerMethod() {}

    class Inner {
        void reachesOuter() {
            outerMethod();
            inheritedMethod();
            outerField = inherited;
        }

        class Deeper {
            void deep() {
                outerMethod();
                int y = inherited + outerField;
            }
        }
    }

    static class Nested {
        static int counter;
        void own() { counter++; helper(); }
        static void helper() {}
    }

    interface Shape {
        class Impl implements Shape {
            int area() { return 0; }
        }
    }
}
