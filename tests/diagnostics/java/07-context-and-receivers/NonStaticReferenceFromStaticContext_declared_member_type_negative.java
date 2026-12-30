//! tests: J07001 member-type-shadows-type-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b4da98e9232d0427
// A member type a class declares shadows its type variable of that name.
class Declares<T> {
    static class T {}

    static T field;

    static void method(T value) {}

    static class Nested extends java.util.ArrayList<T> {}

    interface Bounded<U extends T> {}
}
