//! tests: J09001 declared-member-type
//! expect: none
//! verdict: javac 25.0.5 accept h=7aafb6424399cafa
// A member type a class declares shadows its type variable of that name.
class Declares<T> {
    static class T {
        static int count;

        static void run() {}
    }

    Class<?> own() {
        T.count = 1;
        T.run();
        return T.class;
    }
}
